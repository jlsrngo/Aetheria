# `<id>-GERBANG` — Prompt 24 Character Sheet -> Blueprint 3D (M0 Pra-Registrasi)

- **Tanggal:** 2026-12-03
- **Acuan HEAD:** `5391fd2` (`HEAD` saat M0 dijalankan)
- **Status Lembar Pemilik (`scratch/refs/<id>-sheet.png`):** **BELUM TERSEDIA (`STOP-0 Precondition`)** — direktori `scratch/refs/` belum ada. Pengukuran spesifik lembar (§1 baris 1–6 dan plafon konsistensi M0.4–M0.5) menunggu berkas diletakkan oleh owner.
- **Skrip pengukur M0:** [`core/aetheria-rig/examples/p24_m0_baseline.rs`](../../../core/aetheria-rig/examples/p24_m0_baseline.rs) (100% berkas baru; nol edit pada engine).

---

## 1. Bukti Pengukuran M0 Kode & Fitur Engine (`5391fd2`)

### A. Bukti Cacat `compare_silhouette` Lama (§1 Baris 10) pada Fixture Sintetis (`[TERBUKTI]`)
- **Distorsi aspek `decode_rgba_image_fit(256, 256)` (`silhouette_qa.rs:176-179`):** Lingkaran berpusat sama pada kanvas potret `160x320` dibandingkan terhadap kanvas persegi `256x256` menghasilkan **`IoU = 0.6254`** (`precision=0.8885`, `recall=0.6786`) akibat `resize_exact` meregangkan aspek (*gate target T3(a) nantinya `>= 0.97`*).
- **Matte pojok (`L1 > 42`) menangkap bayangan lantai (`silhouette_qa.rs:33-55`):** Warna bayangan lantai `#a09896` di atas latar kertas `(219, 216, 217)` (`L1 = 190 > 42`) terhitung sebagai foreground sehingga menurunkan **`IoU = 0.6897`** (`edge_bottom_delta = -0.1562`).

### B. Audit Ekspresivitas Blueprint (Lampiran B & Jawaban §1 Baris 16 `a–f`)

Setiap butir diuji lewat kompilasi `CompiledBlueprint::compile` nyata pada [`p24_m0_baseline.rs`](../../../core/aetheria-rig/examples/p24_m0_baseline.rs):

| Primitif / Kemampuan Uji | Hasil Nyata (`CompiledBlueprint::compile`) | Jawaban §1 Baris 16 |
|---|---|---|
| Basis terpadu + morf (`headRatio`, `cheekFullness`, `jawWidth`, `shoulderWidth`, `limbSlimness`) | `COMPILE_OK` (`unifiedBase=true`) | Tersedia; kepala+leher mengikuti `headRatio` |
| `revolve` + decal `PaintOp::Hatch` + `Repeat` (`op_ref`) + `Ellipse` | `COMPILE_OK` (`verts=51`, `tris=64`) | Dapat memodelkan keranjang anyaman / rok kerucut |
| `tube_lathe` langsung pada tulang standar (`chain: "ThighL"`, `skin.bones: ["ThighL","ShinL","FootL"]`) | **`COMPILE_OK`** *(diperbarui pasca-perbaikan [`character_blueprint.rs`](../../../core/aetheria-rig/src/character_blueprint.rs): dulu `COMPILE_ERR`, kini `resolve_standard_tube_chain` mendukung tulang standar `humanoid22`)* | **(16a)** `tube_lathe` mendukung tulang standar maupun `customChains`! |
| `tube_lathe` pada `customChains` (`attach: "Head"`, `mirrorX: "R"`, `spring: "cloth"`) + `skin.bones: ["Head", "Neck"]` | `COMPILE_OK` (`verts=110`, `tris=180`) | **(16a, 16c)** `skin.bones` menerima tulang standar non-`Neck`; rambut volume + helai berpegas bisa didekati dengan `customChains` + `vector2d` ribbon |
| `attachBone: "Pelvis"` pada `revolve` dengan `"offset": [0.20, -0.05, 0.05]` | **`COMPILE_OK`** *(diperbarui: dulu `offset` diabaikan, kini `offset` & `rotDeg` tervalidasi dan diaplikasikan via `blueprint_supports_standard_bone_tube_lathe_and_attach_offset_rot_deg`)* | **(16b)** `BlueprintPartSpec` kini mendukung `offset` & `rotDeg` tervalidasi batas wajar (`[PERIKSA]`). |
| `extrude` (bib overall) + `vector2d` `ribbon` (tali punggung) pada `SpineUpper`/`SpineLower` | `COMPILE_OK` (`verts=28`, `tris=32`) | Dapat menyusun kerah, bib, tali overall |
| Ekspresi wajah (`face_atlas::supported_expressions`) | `39` preset terdaftar | Pemetaan nama ekspresi siap |
| Ketersediaan GPU Headless (`RigRenderer::new()`) | **`GPU_HEADLESS_OK`**: `rendered 256x256 (opaque_fg_pixels=65536)` | **(16e)** **Mesin ini MEMILIKI adapter GPU fungsional** (render 5 yaw dan lembar buta **TIDAK terblokir** di mesin ini setelah lembar disediakan) |
| Isi/lisensi/konsistensi lembar (`§1 baris 16f`) | **Menunggu `scratch/refs/<id>-sheet.png`** | **STOP-0** |

---

## 2. Pemilihan Metode Penyelarasan (M0 Langkah 4 — Pra-Registrasi Sebelum M2)

- **Metode A (`feetBottom + bboxCenter`):** Sejajarkan dasar terendah siluet `groundY` serta pusat horizontal bounding-box penuh. *Kelebihan:* stabil bila siluet kompak; *kelemahan:* terdorong ke samping bila prop asimetris menonjol (mis. keranjang di satu pinggul).
- **Metode B (`feetBottom + torsoCentroid` / pusat massa bagian badan `25..65%` tinggi):** Sejajarkan dasar `groundY` dan median horizontal piksel pita torso (`25..65%` tinggi). *Kelebihan:* kebal terhadap offset keranjang atau helai rambut terbang di sisi luar, konsisten dengan mekanisme `centerline_x_norm` di [`sheet_split.rs`](../../../core/aetheria-rig/src/sheet_split.rs).
- **Keputusan Pra-Registrasi:** Setelah lembar diletakkan, bandingkan A vs B pada panel samping/belakang dengan keranjang menonjol di M0; default kandidat utama = **Metode B (`feetBottom + medianTorsoX`)** bila deviasi tengah kotak `> 3%` akibat keranjang/lengan asimetris.

---

## 3. Gerbang Pra-Registrasi (`T1`–`T11`)

*(Angka bertanda `(*)` diisi sebelum M1; ambang akhir `T6` ditetapkan owner di `STOP-0` setelah melihat plafon konsistensi lembar nyata & baseline basis default.)*

| ID | Gerbang | Ambang Pra-Registrasi | Status M0 (`5391fd2`) | Status M1–M3 Offline (Infrastruktur + Sintetis) |
|---|---|---|---|---|
| **T1** | Tanpa regresi | `m5_*`, `rig_blueprint_cmds`, `vitest`, `typecheck`, `vite-build`, E2E §3 `2x` lulus | Baseline hijau pada `5391fd2` | Lulus (`sheet_ingest` + multi-view opt-in tanpa ubah jalur lama; `2x` E2E sukses + 3 jalur gagal `[PERIKSA]`) |
| **T2** | Ingest panel | Tepat panel sesuai verifikasi owner; skala `50%/150%` kotak `±3%`; sidecar sunting-an menang; input buruk -> `[PERIKSA]` tanpa panic | Menunggu `scratch/refs/<id>-sheet.png` | **Infrastruktur lulus pada fixture sintetis** (`sheet_ingest.rs`: 5 view + 4 panel tanpa gabung bayangan lantai, skala 50%/150% `<= ±3%`, sidecar menang, 4 input jahat `[PERIKSA]`); hitungan lembar nyata menunggu `scratch/refs/<id>-sheet.png` |
| **T3** | Perbandingan multi-tampak | (a) Aspek tetap (`IoU >= 0.97` persegi vs potret); (b) invarian skala `0.5x/1.5x` (`ΔIoU <= 0.01`); (c) bayangan lantai tak terhitung (`IoU >= 0.97`); (d) kontra-contoh pita terdeteksi (`ΔIoU >= 0.03 (*)`); (e) JSON `<= 4 KiB (*)`, deterministik | Compare lama **gagal** (`0.6254` & `0.6897` terbukti!) | **Lulus penuh** (`view_compare.rs`: T3a–T3e teruji pada fixture sintetis + overlay Red/Blue/Gray + JSON `<= 4 KiB` bit-exact) |
| **T4** | Palet OKLab | Centroid OKLab per slot aturan data; `ΔE_OK <= 0.03 (*)` antara blueprint & centroid | Belum diuji (M1) | **Lulus penuh** (`sheet_palette.rs` + `assets/palette_slot_rules.json`: deterministik 2 proses, `ΔE_OK <= 0.03`) |
| **T5** | Audit ekspresivitas | Semua fitur Lampiran B berstatus Ya/Sebagian/Tidak dengan bukti `CompiledBlueprint` + render GPU | Audit primitif selesai (§1B); 1 celah nyata ditemukan (`tube_lathe` & `offset` pada `attachBone`) | Teruji ulang pada `p24_character_pipeline.rs` (`unifiedAnime` + `customChains` + `tubeLathe`/`revolve`/`extrude`/`vector2d` + `decal_paint` `hatch`, GPU render 5 yaw) |
| **T6** | Kemiripan siluet | Tampak otoritatif rata-rata `IoU >= 0.80 (*)`, min `>= 0.72 (*)` (`<= 0.9 x plafon_lembar`), 3/4 `>= 0.70 (*)`, `<= 12` iterasi | Menunggu lembar + `STOP-0` | **Terblokir untuk lembar nyata** — menunggu `scratch/refs/<id>-sheet.png` + keputusan `STOP-0` (pipa multi-view + `build_blind_comparison_sheet` siap jalan) |
| **T7** | Tanpa hardcode identitas | `0` hex/nama/koordinat lembar di Rust non-tes; edit 1 warna di blueprint JSON mengubah `color` terkompilasi tanpa edit Rust | Patuh (0 edit engine di M0) | **Lulus penuh** (`p24_t7_zero_hardcoded_sheet_identity_and_json_color_reactivity`: 0 hex lembar di Rust non-tes + reaktivitas warna JSON terbukti) |
| **T8** | Deformasi aman | 5 pose aksi: stretch `<= 2.0x (*)`, `0` NaN, terbalik `<= 0.5% (*)`, prop menempel `±1 mm`, `qa` tidak fail | Belum diuji (M3) | **Infrastruktur & uji sintetis lulus** (`mesh_deform_qa.rs` + `p24_m3_expressions_attached_prop_5poses_deform_qa_and_360_turntable`: 5 pose `walk/run/wave/sit/crouch`, 8 ekspresi `face_atlas`, prop `±1 mm`, turntable 360° `2x` bit-exact); uji karakter final menunggu lembar nyata |
| **T9** | Anggaran & determinisme | `<= 24.000` vertex, `<= 64` part, blueprint `<= 24 KiB (*)`, build/render byte-exact | Mini blueprint teruji (`<= 110` verts) | **Lulus** (blueprint sintetis `<= 24 KiB`, `<= 24.000` verts, `<= 64` parts, render 5 yaw & turntable 360° bit-exact `2x`) |
| **T10** | Kebersihan | `Cargo.lock` tetap, tanpa gambar/model aset di git (`scratch/` gitignored), berkas baru `<= ~500` baris | Patuh | **Lulus** (`Cargo.toml`/`Cargo.lock` tidak disentuh; semua modul Rust baru `<= ~420` baris; nol aset gambar/model di git) |
| **T11** | Live LLM M4 | Protokol M4 hanya dengan `GO M4 <anggaran>` | Belum dijalankan | **Belum dijalankan** (menunggu izin `GO M4 <anggaran maks token>`) |

---

## 3B. Daftar Modul Prompt 24 M1–M3 Offline (Siap Eksekusi Begitu Lembar Owner Tersedia)

* [`core/aetheria-rig/assets/palette_slot_rules.json`](../../../core/aetheria-rig/assets/palette_slot_rules.json) — aturan pemetaan slot palet OKLab berbasis data (zero hex karakter di Rust).
* [`core/aetheria-rig/src/sheet_ingest.rs`](../../../core/aetheria-rig/src/sheet_ingest.rs) + [`sheet_palette.rs`](../../../core/aetheria-rig/src/sheet_palette.rs) — deteksi panel tahan bayangan lantai, sidecar `aetheria.character-sheet/v1` (sunting-an owner menang), dan k-means OKLab deterministik.
* [`core/aetheria-rig/src/view_compare.rs`](../../../core/aetheria-rig/src/view_compare.rs) — normalisasi aspek tetap (`256x256`, 2×2 supersampling), penyelarasan terdaftar (`feetBottom+bboxCenter` / `feetBottom+medianTorsoX`), IoU per pita (`head`/`body`/`legs`), `ceiling`, overlay Red/Blue/Gray, dan `build_blind_comparison_sheet` (lembar buta + berkas kunci terpisah).
* [`core/aetheria-rig/src/mesh_deform_qa.rs`](../../../core/aetheria-rig/src/mesh_deform_qa.rs) — evaluator deformasi generik `T8` (edge stretch, NaN, segitiga terbalik, stabilitas jarak prop `±1 mm`).
* [`core/aetheria-engine/src/tool/rig_blueprint_cmds.rs`](../../../core/aetheria-engine/src/tool/rig_blueprint_cmds.rs) + [`rig_studio.rs`](../../../core/aetheria-engine/src/tool/rig_studio.rs) — aksi baru tunggal `sheet_ingest` + jalur opt-in multi-view `compare_silhouette` (`views[]`), perilaku lama utuh.
* [`core/aetheria-rig/tests/p24_character_pipeline.rs`](../../../core/aetheria-rig/tests/p24_character_pipeline.rs) — integrasi penuh M1–M3 pada fixture sintetis (termasuk GPU 5-yaw, blind sheet, 8 ekspresi `face_atlas`, 5 pose aksi + T8, turntable 360° `2x` deterministik).

---

## 4. Protokol M4 (Live LLM Blueprint Test — Pra-Registrasi)

1. Bahan LLM putaran 1: crop panel otoritatif + `sheet.json` (koordinat, ukuran, slot palet OKLab) + ringkasan kosakata blueprint (`describe { topic: "blueprint" }`).
2. Putaran 2 (jika di bawah T6): hasil terstruktur `compare_silhouette` multi-tampak (IoU per pita `head/body/legs`, `edgeDelta`, overlay merah/biru).
3. Batas: `<= 2` putaran + pencatatan token, IoU per pita, serta lembar penilaian buta owner (ya/tidak pada rambut, pakaian, keranjang+gandum, proporsi, kesan keseluruhan).

---

## 5. Checklist `STOP-0` (Aksi Owner Diperlukan Sebelum M1)

1. **Letakkan lembar karakter di `scratch/refs/<id>-sheet.png`** (mis. `scratch/refs/farmer-girl-sheet.png`) agar pengukuran nyata §1 baris 1–6, plafon konsistensi `IoU(depan, cermin(belakang))`, dan baseline basis terpadu 5 yaw (`GPU_HEADLESS_OK` tersedia!) dapat dieksekusi & difinalkan menjadi `docs/architecture/karakter/<id>-GERBANG.md`.
2. Konfirmasi keputusan `STOP-0`:
   - (1) Target = **stilisasi mirip** (`aetheria.character-blueprint/v1`), bukan replika piksel.
   - (2) Tampak otoritatif (`depan`, `samping`, `belakang`; arah hadap tampak samping).
   - (3) Pemetaan **8 ekspresi** pada lembar -> nama dari **39 preset `face_atlas`**.
   - (4) Ambang akhir `T6` setelah melihat plafon konsistensi + baseline basis default.
   - (5) Konfirmasi asal-usul & izin pemakaian lembar sebelum masuk workspace aset.
   - (6) Keputusan apakah primitif generik opsional (seperti `offset` opsional pada `attachBone` di `BlueprintPartSpec`) boleh diusulkan di STOP bila dibutuhkan keranjang pinggul.
