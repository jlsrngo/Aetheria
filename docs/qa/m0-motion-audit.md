# Laporan Audit Kompatibilitas M0 — Sumber Gerak (`aetheria-rig`)

* **Tanggal audit:** `2026-11-29`
* **Commit baseline:** `d0bdb85` (tanpa mengubah kode rig/engine/UI; hanya menambah example CLI [`motion_audit.rs`](../../core/aetheria-rig/examples/motion_audit.rs) dan dokumentasi M0).
* **Perintah reproduksi (debug build, tanpa `--release`):**
  ```powershell
  cargo run -p aetheria-rig --example motion_audit -- <s1.glb> <s2_*.bvh> <s3_*.bvh>
  ```
* **Prinsip evaluasi:** Hanya angka mentah dan fakta struktur kode yang dilaporkan; tidak ada penilaian subjektif ("lebih halus/natural/bagus").

---

## 0. Koreksi terhadap klaim §1 Prompt 18 (hasil verifikasi primer)

1. **S1 (Quaternius Universal Animation Library):**
   * §1 menyebut format `glb`/`fbx` tidak disebut di OpenGameArt dan paket Standard berisi 45 animasi.
   * **Fakta primer:** Halaman penulis `quaternius.com/packs/universalanimationlibrary.html` secara eksplisit mencantumkan `Formats: FBX GLB Blend`, dan arsip `universal_animation_librarystandard.zip` (`14.54 MB`) berisi `Godot/AnimationLibrary_Godot_Standard.glb` (`6.67 MB`), `Unity/AnimationLibrary_Unity_Standard.fbx`, dan `Unreal Engine/AL_Standard.fbx`. Di dalam `.glb` terdapat **46 track animasi** (`A_TPose` + 45 klip aksi).
   * **Catatan lisensi situs:** Arsip menyertakan `License.txt` **CC0 1.0 Universal**, tetapi halaman lisensi global `quaternius.com/license.html` (diperbarui `2026-08-28`) menampilkan *Quaternius Asset License (QAL) v1.0* (melarang redistribusi aset mentah). Detail verbatim di [LISENSI-DATA-GERAK.md](../legal/LISENSI-DATA-GERAK.md).
2. **S2 (100STYLE):**
   * §1 menyebut ukuran `100STYLE.zip` 1,5 GB dan data berlabel 14,8 GB.
   * **Fakta primer (Zenodo API `8127870`):** `100STYLE.zip` = `1,468,515,354` byte (`1,400.49 MiB` / `1.47 GB`), `100Style-Labelled-Data.zip` = `14,751,560,934` byte (`14,068.18 MiB` / `14.75 GB`).
   * **Temuan L5 penting:** Halaman resmi penulis (`https://www.ianxmason.com/100style/`) menyediakan **810 tautan unduh `.bvh` individual**, sehingga M0 dapat mengaudit 3 klip asli (`11.04 MiB` total) **tanpa** mengunduh `100STYLE.zip` 1,40 GiB.
   * **Jumlah sendi:** Halaman penulis menyebut "28 bone skeleton" (termasuk 5 `End Site`); jumlah `ROOT`+`JOINT` aktual di BVH adalah **23 sendi** (72 channel).
3. **S3 (CMU Graphics Lab Mocap):**
   * §1 menyebut syarat hanya terbaca di halaman pihak ketiga 4TU dan `resources.php` CMU tidak memuat lisensi.
   * **Fakta primer:** Halaman utama resmi CMU (`https://mocap.cs.cmu.edu/`) **memuat teks lisensi & acknowledgment langsung** (bukan hanya 4TU).
   * **Tautan cgspeed:** `sites.google.com/a/cgspeed.com/...` dan `www.cgspeed.com` memutus koneksi TLS saat diuji; sampel BVH M0 diambil dari mirror publik `una-dinosauria/cmu-mocap` yang memuat rilis cgspeed 2010 beserta `READMEFIRST.txt` asli Bruce Hahne.

---

## 1. Tabel Kompatibilitas Ringkas M0 (5 butir wajib)

| Butir Audit | **S1 — Quaternius Standard (`.glb`)** | **S2 — 100STYLE (`.bvh` XSens)** | **S3 — CMU cgspeed 2010 (`.bvh`)** |
|---|---|---|---|
| **1. Lisensi primer (L1)** | **TERBACA:** `CC0 1.0 Universal` (`License.txt` dalam zip + OGA + halaman paket); catatan QAL v1.0 di situs utama | **TERBACA:** `CC BY 4.0 International` (Zenodo `8127870` + `ianxmason.com/100style/`) — **wajib atribusi (L3)** | **TERBACA:** Ketentuan langsung `mocap.cs.cmu.edu` — boleh dalam produk komersial, **dilarang jual ulang data langsung walau terkonversi**, acknowledgment diminta (L3) |
| **2. Parsing & skala** | `LoadedGltfModel::load_from_path`: **LULUS**. 55 node, 1 mesh, 1 skin, 46 animasi, `~30.0 fps` (`dt=0.0333s`), `rest_height=1.8287m`, `min_y=0.0005m` (unit meter) | `BvhClip::parse`: **LULUS** (3/3 berkas). `60.00 fps` (`frame_time=0.016667s`), 23 sendi, 72 ch, durasi `35.0–131.6s`. `max_offset=43.744` (cm) -> `auto_scale=0.006` (~skala chibi 0,6× meter) | `BvhClip::parse`: **LULUS** (3/3 berkas). `120.00 fps` (`frame_time=0.008333s`), 31 sendi, 96 ch, durasi `0.08–52.54s`. `max_offset=7.405–7.913` (**unit CMU = 0.056444 m/unit**) -> **salah terdeteksi cm** oleh `auto_scale=0.006` (~9,4× terlalu kecil!) |
| **3. Pemetaan sendi & tak terpetakan** | `humanoid_map`: **0/53 terpetakan** (prefix `DEF-` + `.L`/`.R`). `map_bvh_joint_to_bone`: **1/53** (`root` saja). Semua 20 tulang inti tubuh berprefix `DEF-*` tak terpetakan | `map_bvh_joint_to_bone`: **6/23 terpetakan, 17/23 TAK TERPETAKAN**, dan **2/6 SALAH PETA** (`LeftShoulder`/`RightShoulder` dipetakan ke `Clavicle`, padahal di 100STYLE `Collar`=klavikula & `Shoulder`=lengan atas). **Seluruh kaki (`Hip/Knee/Ankle/Toe`) dan lengan bawah (`Elbow/Wrist`) tak terpetakan!** | `map_bvh_joint_to_bone`: **23/31 terpetakan, 8/31 tak terpetakan** (`LHipJoint`, `RHipJoint` konektor 0-keyframe; 6 sendi jari/ibu jari yang memang tidak direkam CMU). **2 target ganda** (`LowerBack+Spine -> SpineLower`, `Neck+Neck1 -> Neck`) |
| **4. Sifat klip (akar, loop, lompatan)** | **Mayoritas in-place** (`Walk_Loop`, `Walk_Formal_Loop`, `Idle_Loop`, `Jog_Fwd_Loop` semua `net=0.000m`; hanya `Roll_RM` & `Sword_Attack_RM` punya root motion). Loop sangat rapat (`0.00–1.20°`). `max_jump`: `0.69°` (`Idle_Loop`), `15.91°` (`Walk_Loop`), `17.33°` (`Walk_Formal_Loop`) | **Ada gerak akar penuh** (`Neutral_FW` raw `9303.7 cm` = `93.04 m`, `55.82 m` @`0.006`). **Bukan loop siap pakai** (rekaman penuh 35–131 detik berisi T-pose awal/akhir & berputar; butuh potong segmen pakai `Frame_Cuts.csv`). Sangat mulus per frame (`max_jump` semua sendi `17.3–19.7°` di jari kaki; sendi inti `< 5°/frame`) | **Ada gerak akar** (`07_01`: raw `63.63` unit = `3.59 m` asli / `1.36 m/s`, tapi jadi `0.382 m` / `0.145 m/s` @`auto_scale=0.006`). **Frame 0 = T-pose sintetis cgspeed** -> lonjakan `78.6°–91.1°` di `f0->f1`! Tanpa `f0`, `max_jump` `07_01` = `15.81°` (`RightToeBase`), `17_01` = `64.28°` (`RightToeBase`, `LThumb` unmapped `168.37°`). `82_01` hanya 11 frame (`0.083s`) |
| **5. Jalur ke rig (`TimelineBeat.bvh` + `sample_pose_grounded`)** | **Tidak langsung masuk `TimelineBeat.bvh`** (hanya baca `.bvh`). Jalur `gltf_actor.rs` memainkan klip hanya pada mesh `.glb` itu sendiri (`model_path` + `model_animation`) tanpa melalui `SkeletonPose` / `sample_pose_grounded`. Butuh adaptor impor glTF -> `SkeletonPose` (atau retarget `DEF-*`) di M1. **Peringatan M1:** `Walk_Loop` & `Walk_Formal_Loop` **in-place (`v_root = 0`)** | **Langsung dibaca `TimelineBeat.bvh`**, tetapi **kaki tidak bergerak sama sekali** (`kneeL/R = 0.0..5.0°`) sebelum pemetaan XSens (`Chest2..4`, `Collar`, `Shoulder`, `Elbow`, `Wrist`, `Hip`, `Knee`, `Ankle`, `Toe`) dan pemotongan jendela frame (`Frame_Cuts.csv` / sub-clip) ditambahkan di lapisan impor M1 | **Langsung dibaca `TimelineBeat.bvh`**, kaki langsung menekuk (`kneeL = 0.0..67.2°`), tetapi ada **4 cacat impor serius:** (a) `auto_scale=0.006` mengecilkan gerak akar ~9,4×, (b) frame 0 T-pose menyebabkan lonjakan `78–91°` saat loop, (c) `sample_pose_grounded` hanya mengangkat jika `foot_y < 0.055`, tidak menurunkan saat melayang (`lower_foot_y = 0.0714..0.1379m`), (d) akumulasi ganda `LowerBack+Spine` & `Neck+Neck1` |

---

## 2. Data Mentah Keluaran `motion_audit` per Sampel

### 2.1 S1 — `AnimationLibrary_Godot_Standard.glb` (cuplikan klip kandidat M1 dari 46 klip)

* Metadata model: `nodes=55 | meshes=1 | skins=1 | animations=46 | min_y=0.0005m | rest_height=1.8287m | skin_joints=53`
* `humanoid_mapped`: `[]` (`0/53`)
* `bvh_mapper_matched`: `1/53` (`root -> Pelvis`)
* **Daftar 52 `unmapped` skin joints (selain `root`):**
  * Inti tubuh (20): `DEF-hips`, `DEF-spine.001`, `DEF-spine.002`, `DEF-spine.003`, `DEF-neck`, `DEF-head`, `DEF-shoulder.L`, `DEF-upper_arm.L`, `DEF-forearm.L`, `DEF-hand.L`, `DEF-shoulder.R`, `DEF-upper_arm.R`, `DEF-forearm.R`, `DEF-hand.R`, `DEF-thigh.L`, `DEF-shin.L`, `DEF-foot.L`, `DEF-toe.L`, `DEF-thigh.R`, `DEF-shin.R`, `DEF-foot.R`, `DEF-toe.R` (22 sendi inti!).
  * Jari (30): `DEF-f_{index,middle,pinky,ring}.{01..03}.{L,R}`, `DEF-thumb.{01..03}.{L,R}`.

| Klip (`.glb`) | Durasi (s) | Keyframe | FPS (~) | Root node | Path XZ (m) | Net XZ (m) | Speed (m/s) | In-place | Loop mean / max (°) | Max `\|Δsudut\|` / frame |
|---|---:|---:|---:|---|---:|---:|---:|---|---:|---|
| `Walk_Loop` | 1.333 | 41 | 30.0 | `DEF-hips` | 0.267 | 0.000 | 0.200 | `false`* | 0.00 / 0.00 | `DEF-shin.R @k4` **15.91°** |
| `Walk_Formal_Loop` | 1.333 | 41 | 30.0 | `DEF-hips` | 0.169 | 0.000 | 0.127 | `false`* | 0.02 / 1.20 | `DEF-shin.R @k5` **17.33°** |
| `Idle_Loop` | 2.500 | 76 | 30.0 | `DEF-hips` | 0.039 | 0.000 | 0.015 | `true` | 0.04 / 0.39 | `DEF-shin.R @k8` **0.69°** |
| `Idle_Talking_Loop` | 2.933 | 89 | 30.0 | `DEF-hips` | 0.027 | 0.000 | 0.009 | `true` | 0.00 / 0.00 | `DEF-f_middle.03.L @k37` **11.41°** |
| `Jog_Fwd_Loop` | 0.933 | 29 | 30.0 | `DEF-hips` | 0.984 | 0.000 | 1.054 | `false`* | 0.02 / 0.65 | `DEF-shin.L @k0` **60.93°** |
| `Crouch_Fwd_Loop` | 2.000 | 61 | 30.0 | `DEF-hips` | 0.262 | 0.000 | 0.131 | `false`* | 0.00 / 0.00 | `DEF-thigh.R @k12` **16.20°** |
| `Sprint_Loop` | 0.667 | 21 | 30.0 | `DEF-hips` | 0.562 | 0.000 | 0.842 | `false`* | 0.02 / 0.65 | `DEF-shin.R @k14` **67.87°** |
| `Roll_RM` | 1.467 | 45 | 30.0 | `root` | 4.991 | 4.991 | 3.403 | `false` | 26.30 / 104.35 | `DEF-shin.L @k2` **73.84°** |
| `Sword_Attack_RM` | 1.533 | 47 | 30.0 | `root` | 1.501 | 1.501 | 0.979 | `false` | 0.00 / 0.04 | `DEF-thigh.R @k9` **40.58°** |

> `*` Catatan: pada `Walk_Loop`, `Walk_Formal_Loop`, `Jog_Fwd_Loop`, `Crouch_Fwd_Loop`, dan `Sprint_Loop`, **`net = 0.000 m`** (karakter berjalan di tempat / *in-place* — path XZ non-nol hanyalah ayunan pinggul bolak-balik di tempat). Hanya klip berakhiran `_RM` (`Roll_RM`, `Sword_Attack_RM`) yang memiliki translasi maju pada node `root`.

### 2.2 S2 — 100STYLE (`Neutral_FW.bvh`, `Neutral_ID.bvh`, `Proud_FW.bvh`)

* **Sendi terpetakan (6/23):** `Hips -> Pelvis`, `Chest -> SpineUpper`, `Neck -> Neck`, `Head -> Head`, `RightShoulder -> ClavicleR` *(salah semantik)*, `LeftShoulder -> ClavicleL` *(salah semantik)*.
* **Sendi TAK terpetakan (17/23):** `Chest2`, `Chest3`, `Chest4`, `RightCollar`, `RightElbow`, `RightWrist`, `LeftCollar`, `LeftElbow`, `LeftWrist`, `RightHip`, `RightKnee`, `RightAnkle`, `RightToe`, `LeftHip`, `LeftKnee`, `LeftAnkle`, `LeftToe`.
* **Target ganda:** tidak ada (`[]`).

| Berkas | Frame | FPS | Durasi (s) | `max_offset` / `auto_scale` | Root XZ raw / scaled (m) | Net XZ (m) | Speed scaled (m/s) | Loop f0->end mean / max (°) | Max `\|Δsudut\|` all / mapped | Grounded probe (`NaN`, `lower_foot_y`, `kneeL`, `kneeR`, clamp) |
|---|---:|---:|---:|---|---:|---:|---:|---:|---|---|
| `Neutral_FW.bvh` | 7896 | 60.0 | 131.586 | `43.744` / `0.006` | `9303.70` / `55.822` | 0.305 | 0.424 | 6.54 / 40.31 | `LeftToe @f100` **17.32°** / `LeftShoulder @f7603` 4.62° | NaN=0 · `foot_y=[0.0550..0.0555]m` · `kneeL=[0.0..5.0]°` · `kneeR=[0.0..5.0]°` · clamp=0 |
| `Neutral_ID.bvh` | 2103 | 60.0 | 35.034 | `43.744` / `0.006` | `678.59` / `4.072` | 0.112 | 0.116 | 12.93 / 71.68 | `LeftToe @f169` **17.92°** / `Hips @f184` 3.89° | NaN=0 · `foot_y=[0.0550..0.0555]m` · `kneeL=[0.0..5.0]°` · `kneeR=[0.0..5.0]°` · clamp=0 |
| `Proud_FW.bvh` | 6563 | 60.0 | 109.369 | `43.744` / `0.006` | `9325.11` / `55.951` | 0.067 | 0.512 | 21.25 / 82.84 | `RightToe @f3340` **19.66°** / `Hips @f583` 3.74° | NaN=0 · `foot_y=[0.0550..0.0555]m` · `kneeL=[0.0..5.0]°` · `kneeR=[0.0..5.0]°` · clamp=0 |

### 2.3 S3 — CMU cgspeed 2010 (`07_01.bvh`, `82_01.bvh`, `17_01.bvh`)

* **Sendi terpetakan (23/31):** `Hips`, `LeftUpLeg`, `LeftLeg`, `LeftFoot`, `LeftToeBase`, `RightUpLeg`, `RightLeg`, `RightFoot`, `RightToeBase`, `LowerBack` + `Spine` -> `SpineLower`, `Spine1` -> `SpineUpper`, `Neck` + `Neck1` -> `Neck`, `Head`, `LeftShoulder` -> `ClavicleL`, `LeftArm`, `LeftForeArm`, `LeftHand`, `RightShoulder` -> `ClavicleR`, `RightArm`, `RightForeArm`, `RightHand`.
* **Sendi TAK terpetakan (8/31):** `LHipJoint`, `RHipJoint` (konektor 0-keyframe), `LeftFingerBase`, `LeftHandIndex1`, `LThumb`, `RightFingerBase`, `RightHandIndex1`, `RThumb` (sendi jari tidak direkam oleh CMU).
* **Target ganda (2):** `SpineLower: ["LowerBack", "Spine"]`, `Neck: ["Neck", "Neck1"]`.

| Berkas | Frame | FPS | Durasi (s) | `max_offset` / `auto_scale` | Root XZ raw / scaled (m) | Net XZ (m) | Speed scaled (m/s) | Loop f0->end / f1->end (°) | Max `\|Δsudut\|` `[0..N]` / `[1..N]` mapped | Grounded probe (`NaN`, `lower_foot_y`, `kneeL`, `kneeR`, clamp) |
|---|---:|---:|---:|---|---:|---:|---:|---:|---|---|
| `07_01.bvh` | 317 | 120.0 | 2.633 | `7.405` / `0.006` | `63.63` / `0.382` *(asli 3.59m)* | 0.381 | 0.145 *(asli 1.36)* | 19.96/83.99 · 18.57/66.36 | `RightArm @f0` **78.61°** / `RightToeBase @f36` **15.81°** | NaN=0 · `foot_y=[0.0714..0.1379]m` · `kneeL=[0.0..67.2]°` · `kneeR=[0.0..64.7]°` · clamp=0 |
| `82_01.bvh` | 11 | 120.0 | 0.083 | `7.410` / `0.006` | `0.03` / `0.000` | 0.000 | 0.002 | 32.53/91.13 · 0.40/2.69 | `Hips @f0` **91.13°** / `LeftToeBase @f9` **1.73°** | NaN=0 · `foot_y=[0.0665..0.1336]m` · `kneeL=[0.0..68.5]°` · `kneeR=[0.0..68.5]°` · clamp=0 |
| `17_01.bvh` | 6306 | 120.0 | 52.541 | `7.913` / `0.006` | `615.52` / `3.693` *(asli 34.74m)* | 0.199 | 0.070 *(asli 0.66)* | 22.06/102.04 · 14.43/70.29 | `LThumb @f1053` **168.37°** / `RightToeBase @f3915` **64.28°** | NaN=0 · `foot_y=[0.0574..0.1426]m` · `kneeL=[0.0..48.5]°` · `kneeR=[0.0..63.7]°` · clamp=0 |

---

## 3. Batasan Teknis yang Ditemukan pada Jalur Impor Rig Saat Ini (`bvh.rs` & `gltf_model.rs`)

1. **`bvh.rs::auto_scale` salah mengklasifikasi unit CMU:** aturan `if max_off > 5.0 { 0.006 } else { 0.62 }` menganggap `max_off = 7.41` (unit CMU = `0.056444 m/unit`) sebagai sentimeter (`0.006`), sehingga gerak akar CMU menyusut ~9,4× dibanding meter nyata (~6,2× dibanding rasio tinggi kaki chibi `RigProportions::default()` `0.530m / 0.809m`).
2. **`bvh.rs::map_bvh_joint_to_bone` tidak mengenali skema nama XSens 100STYLE maupun Rigify `DEF-*`:**
   * Pada **S2 (100STYLE)**, `LeftShoulder`/`RightShoulder` bentrok dengan konvensi Mixamo (`Clavicle`), sedangkan `LeftCollar`/`RightCollar`, `Chest2..4`, `Elbow/Wrist`, dan seluruh kaki (`Hip/Knee/Ankle/Toe`) tidak terpetakan sama sekali. Pemetaan M1 perlu deteksi konvensi skeleton per klip (mis. jika ada `LeftCollar` + `LeftHip` -> mode XSens/100STYLE).
   * Pada **S1 (Quaternius `.glb`)**, seluruh 22 tulang inti memakai prefix `DEF-` (`DEF-hips`, `DEF-upper_arm.L`, dst.), sehingga `gltf_model.rs::build_humanoid_bone_map` menghasilkan `0/53` dan `map_bvh_joint_to_bone` hanya `1/53`.
3. **Frame 0 T-pose & klip tak terpotong:**
   * **S3 (cgspeed)** menyisipkan T-pose sintetis di frame 0 -> `BvhClip::sample_pose` yang me-loop `0..N` dan memakai `p_ref = eval_frame_pose(0)` menghasilkan lonjakan `78°–91°` di awal loop.
   * **S2 (100STYLE)** menyimpan take panjang (35–131 detik) berisi T-pose awal/akhir dan putar balik -> M1 perlu pemotongan jendela frame (`start_frame..end_frame` berdasar `Frame_Cuts.csv` / segmen jalan lurus).
4. **Grounding satu arah pada `sample_pose_grounded`:** saat ini hanya mengangkat pelvis bila `min_foot_y < ankle_h` (`0.055 m`), dan **tidak menurunkan** pelvis ketika retargeting FK membuat kaki terendah melayang (`0.071–0.138 m` pada CMU `07_01` & `82_01`).
5. **Klip in-place S1 vs metrik kunci kaki M1:** `Walk_Loop` dan `Walk_Formal_Loop` di S1 Standard `.glb` memiliki `net_xz = 0.000 m` (in-place). Jika S1 masuk M1, metrik `kecepatan_kaki / v_badan` tidak bisa memakai `v_root = 0`; perlu diputuskan di STOP-0 apakah S1 diuji pada kecepatan target tetap (mis. `1.15 m/s` atau kecepatan stride terukur) atau hanya S2/S3 yang masuk jalur mocap ber-root-motion.

---

## 4. Usulan Ambang M1 (Menunggu Pengesahan Owner di STOP-0)

Sesuai Prompt 18 §4 M1 (tidak boleh diubah setelah hasil M1 dilihat):

| Metrik | Definisi | Baseline prosedural (jalan 1,15 m/s, `990f261`) | Ambang usulan M1 |
|---|---|---|---|
| Kunci kaki | Rata-rata kecepatan horizontal dunia kaki paling diam ÷ kecepatan badan (jendela steady 12–88%) | `0,00` (pada 2,3 m/s: `0,44`) | `≤ 0,05` |
| Pangsa frame kaki diam | Fraksi frame dengan min kecepatan dua kaki `< 0,10 m/s` | `1,00` | `≥ 0,90` |
| Tinggi pergelangan terendah vs lantai (`0,055 m`) | Rentang min–maks pergelangan lebih rendah dari dua kaki | `0,055–0,073 m` | Dalam `±0,01 m` (`0,045–0,065 m`) |
| Tekukan lutut kiri | min / rata-rata / maks | `5,0° / 28,0° / 65,0°` (fraksi `< 5° ≈ 0,30`) | **Lapor saja** |
| Kontinuitas lutut | `\|Δtekukan\|` per sampel pada 240 fps: maks ÷ median | `9,4° / 0,80° ≈ 12×` | `≤ 4×` |
| Tak meledak | Tanpa NaN, `0° ≤ tekukan ≤ 150°` | — | `0` pelanggaran |
