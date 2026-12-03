# Karakter Multi-View Sheet → 3D yang Bisa Bergerak

> **Status:** riset / proposal. Tidak ada model 3D yang dihasilkan, di-rig, atau dianimasikan pada laporan ini.
>
> **Baseline kode Aetheria:** commit `14dc2f8` (`docs(references): add Spine Runtimes motion adoption research`, 2026-12-03), dipakai sebagai acuan line number.
>
> **Fokus:** bagaimana mengubah sheet karakter dengan lima view tubuh, ekspresi wajah, pose aksi, dan prop menjadi aset yang bisa bergerak di Aetheria; apa yang sudah tersedia, apa yang masih gap, dan rencana implementasinya.
>
> **Batas bukti:** sheet contoh dianalisis secara visual dari lampiran percakapan. File sheet belum ada di workspace, sehingga tidak ada eksekusi `visual_hull`, `cutout_bind`, Blender, atau auto-rig pada laporan ini.

**Daftar isi:** [Ringkasan](#1-ringkasan-eksekutif) · [Ruang lingkup](#2-ruang-lingkup-metode-dan-batas-bukti) · [Aset](#3-aset-yang-dimiliki) · [Definisi](#4-definisi-3d-yang-bisa-bergerak) · [Kemampuan Aetheria](#5-kemampuan-aetheria-saat-ini) · [Tiga jalur](#6-tiga-jalur-yang-realistis) · [Pipeline](#7-pipeline-yang-disarankan) · [Detail teknis](#8-detail-teknis-yang-menentukan-hasil) · [Rencana kerja](#9-gap-dan-rencana-implementasi) · [QA](#10-qa-dan-acceptance) · [Risiko](#11-risiko-dan-keputusan-terbuka) · [Referensi](#12-referensi) · [Lampiran](#13-lampiran)

---

## 1. Ringkasan eksekutif

Sheet karakter yang lengkap dengan lima view tubuh memang terlihat seperti "aset yang sudah jadi". Secara teknis, itu baru **referensi multi-view**. Untuk menjadi 3D yang bisa bergerak, masih ada empat komponen yang harus ada: mesh, skeleton, skin weights, dan animation clip.

Kesimpulan utama:

1. **Sheet ini cukup untuk rekonstruksi kasar dan rig 2.5D, bukan rig 3D produksi tanpa cleanup.** Lima view memberi informasi siluet yang berguna, tetapi belum ada mesh, topologi, UV, bone, atau weights.
2. **Lima view belum 360° penuh.** Front 0°, 3/4 front 45°, side 90°, 3/4 back 135°, back 180°. Sisi 225°–315° tidak ada. Untuk body yang simetris, sisi itu bisa dicerminkan; untuk basket yang asimetris, tidak.
3. **`visual_hull` menghasilkan mesh statis.** Aetheria bisa membangun mesh bertesktur dari 2–12 view, tetapi output-nya belum punya skeleton. Untuk menggerakkannya, mesh harus di-rig di Blender/Rigify, Mixamo, atau UniRig.
4. **`cutout_bind` bisa memberi gerak cepat, tetapi bukan 360°.** Rig 2.5D punya empat slot view (`front`, `three_quarter`, `side`, `back`). Sheet ini punya 3/4 back yang belum punya slot khusus. Hasilnya diskret dan bisa pop saat view berganti.
5. **Gap terbesar bukan renderer, melainkan persiapan aset dan rigging.** Aetheria belum punya pemecah sheet per view yang otomatis, segmentasi bagian tubuh, auto-skeleton, atau inpainting tekstur belakang.
6. **Rekomendasi:** mulai dari `sheet_split` (P0), lalu visual hull body-only + mirroring (P1), lalu rig di Blender/UniRig (P2). Jalur 2.5D cutout bisa berjalan paralel kalau targetnya animasi cepat, bukan 360° kontinu.

Prioritas yang disarankan:

| Prioritas | Pekerjaan | Alasan |
|---|---|---|
| **P0** | `sheet_split`: crop 5 view, hapus background/bayangan, normalisasi tinggi/kaki/centerline, `views.json` | Membuka jalur visual hull dan cutout; input saat ini masih manual |
| **P1** | Visual hull body-only, mirroring sisi 225°–315°, prop terpisah, QA siluet | Menghasilkan mesh 3D statis yang layak untuk di-rig |
| **P2** | Rig bridge: Blender/Rigify atau UniRig, export GLB/VRM, weight QA | Titik di mana mesh berubah menjadi karakter yang bisa bergerak |
| **P3** | `three_quarter_back` di cutout rig + ekspresi sebagai skin | Menutup gap 2.5D untuk sheet dengan lima view |

---

## 2. Ruang lingkup, metode, dan batas bukti

### 2.1 Ruang lingkup

Laporan ini menjawab:

- Apa yang sebenarnya dimiliki sheet ini, dan apa yang belum.
- Jalur mana yang paling realistis untuk menghasilkan karakter yang bisa bergerak.
- Bagian mana yang sudah bisa dikerjakan Aetheria hari ini, dan bagian mana yang masih gap.
- Bagaimana urutan kerja, acceptance criteria, dan risikonya.

Laporan **tidak**:

- menjalankan rekonstruksi 3D pada sheet contoh;
- menjalankan Blender, Mixamo, UniRig, atau model image-to-3D;
- memberi nasihat hukum final;
- menjanjikan kualitas artistik atau hasil produksi tanpa cleanup.

### 2.2 Metode

1. Menganalisis isi sheet secara visual: jumlah view, sudut, ekspresi, pose, detail, dan prop.
2. Membaca source code Aetheria yang relevan: `visual_hull.rs`, `cutout_rig.rs`, `cutout_slice.rs`, `rig_studio.rs`, `image_to_3d.rs`, `auto_weight.rs`, `gltf_actor.rs`, `gltf_clip_retarget.rs`, `turnaround_bake.rs`, `sdf_extrude.rs`, dan `camera_fit.rs`.
3. Mencocokkan kemampuan kode dengan kebutuhan pipeline sheet → aset bergerak.
4. Menyusun gap, rencana kerja, dan QA yang bisa diuji.

### 2.3 Batas bukti

- Tidak ada file sheet di workspace saat laporan ditulis; gambar hanya dianalisis dari lampiran.
- Tidak ada eksekusi `visual_hull`, `cutout_slice`, `cutout_bind`, `bake_turnaround`, Blender, atau sidecar image-to-3D.
- Klaim kualitas visual hull, auto-rig, dan image-to-3D berasal dari dokumentasi dan karakteristik algoritma, bukan benchmark lokal.
- Line number mengacu pada commit `14dc2f8`; line number dapat bergeser setelah perubahan berikutnya.
- Laporan ini tidak mengubah kode runtime.

### 2.4 Istilah

| Istilah | Arti dalam laporan ini |
|---|---|
| **Model sheet** | Lembar referensi berisi beberapa view, ekspresi, pose, dan detail karakter |
| **Cutout sheet** | Lembar yang bagian tubuhnya sudah terpisah dan siap di-bind ke bone |
| **Mesh** | Geometri 3D (vertex, edge, face, UV) |
| **Rig / skeleton** | Hierarki bone yang menggerakkan mesh |
| **Skin weights** | Bobot pengaruh bone pada tiap vertex |
| **Visual hull** | Rekonstruksi volume dari irisan siluet multi-view |
| **2.5D cutout** | Karakter 2D berlapis yang digerakkan bone, dengan view terbatas |
| **Bake turnaround** | Render model 3D menjadi atlas sprite dari N sudut |
| **Auto-rig** | Pembuatan skeleton + weights otomatis dari mesh |
| **T-pose / A-pose** | Pose netral dengan lengan terbuka, memudahkan rigging |

---

## 3. Aset yang dimiliki

### 3.1 Isi sheet

| Elemen | Jumlah | Posisi | Fungsi untuk pipeline | Batas |
|---|---:|---|---|---|
| View tubuh | 5 | Baris atas kiri | Siluet untuk visual hull; slot cutout | Hanya 0°–180°; pose tidak T-pose |
| Ekspresi wajah | 8 | Kanan atas | Texture swap / skin / blend shape | Hanya tampak depan |
| Pose aksi | 5 | Baris bawah kiri | Referensi animasi dan key pose | Bukan input multi-view |
| Detail | 4 | Kanan bawah | Referensi tekstur (mata, rambut, kerah, anyaman) | Tidak bisa langsung jadi mesh |
| Prop | 3 | Kanan bawah | Basket, wheat, sepatu sebagai aset terpisah | Perlu dimodelkan/dipotong sendiri |

View tubuh yang tersedia:

| Label | Sudut asumsi | Berguna untuk |
|---|---:|---|
| FRONT | 0° | Siluet depan, tekstur wajah |
| 3/4 FRONT | 45° | Volume dada, lengan, basket |
| SIDE | 90° | Kedalaman tubuh, hidung, sepatu |
| 3/4 BACK | 135° | Punggung, rambut belakang, basket |
| BACK | 180° | Siluet belakang, tekstur punggung |

Sudut 225°, 270°, dan 315° tidak ada. Untuk body yang dianggap simetris, ketiganya bisa dicerminkan dari 135°, 90°, dan 45°. Untuk basket yang asimetris, mirroring akan menempatkan basket di sisi yang salah.

### 3.2 Yang sudah lengkap dan yang belum

**Sudah lengkap sebagai referensi:**

- Siluet tubuh dari lima arah.
- Proporsi karakter, warna, dan gaya.
- Ekspresi wajah untuk close-up.
- Pose aksi untuk referensi animasi.
- Detail tekstur dan prop.

**Belum ada sebagai aset rig-ready:**

- Mesh 3D dengan topologi dan UV.
- Skeleton humanoid.
- Skin weights.
- Animation clip.
- Pose T/A yang bersih.
- View 225°–315°.
- Konsistensi detail antar view (rambut, lipatan baju, posisi basket).
- Alpha mask yang bersih dari background dan bayangan.

### 3.3 Implikasi

Sheet ini cukup untuk:

- membuat **visual hull kasar** dari body;
- membuat **cutout 2.5D** jika bagian tubuh dipisahkan manual;
- menjadi referensi tekstur dan proporsi untuk rig 3D manual.

Sheet ini **belum cukup** untuk:

- rig 3D produksi tanpa cleanup;
- auto-rig yang langsung bagus;
- klaim 360° penuh tanpa mirroring atau tambahan view;
- animasi wajah 3/4 tanpa tekstur tambahan.

---

## 4. Definisi "3D yang bisa bergerak"

Ada dua hal berbeda yang sering tercampur:

1. **Mesh 3D yang bisa diputar** — hanya geometri + tekstur. Bisa diorbit 360°, tetapi belum tentu bisa berpose.
2. **Mesh 3D yang bisa berartikulasi** — geometri + skeleton + weights + animasi. Bisa walk, wave, jump, dan sebagainya.

`visual_hull` menghasilkan nomor 1. `cutout_bind` menghasilkan versi 2.5D dari nomor 2. Untuk nomor 2 yang benar-benar 3D, rigging adalah langkah wajib.

| Bentuk aset | Rotasi | Artikulasi | Contoh di Aetheria |
|---|---|---|---|
| Mesh statis | 360° kontinu | Tidak | `visual_hull` GLB, `sdf_extrude` |
| 2.5D cutout | 4 view diskret | Ya | `cutout_bind` + `rig-film.json` |
| 3D rigged | 360° kontinu | Ya | `.glb`/`.vrm` + `gltf_actor` |
| Atlas hasil bake | N sudut diskret | Tidak (frame statis) | `bake_turnaround` |
| Atlas animasi | N sudut × frame | Ya, tetapi berat | Render per frame |

Tier yang dipakai di laporan raster-360 tetap berlaku:

| Tier | Input | Teknologi | Klaim yang jujur |
|---|---|---|---|
| 0 | GLB/VRM/OBJ | Renderer 3D | 360° penuh, real-time |
| 1 | Raster | Image-to-3D + bake | 360° dari model 3D; kualitas tergantung model |
| 2 | Raster + multi-view | Visual hull + bake | 360° non-AI; butuh beberapa view |
| 3 | Raster | Cutout 2.5D | 2.5D / view terbatas; bukan 360° |

Sheet ini berada di **Tier 2** untuk geometri dan **Tier 3** untuk cutout. Untuk mencapai Tier 0/1 yang bisa berartikulasi, rigging tetap diperlukan.

---

## 5. Kemampuan Aetheria saat ini

### 5.1 Visual hull

`aetheria-rig/src/visual_hull.rs`:

- `VisualHullView` (line 19) membawa `yaw_deg`, `pitch_deg`, `width`, `height`, dan `rgba`.
- `VisualHullOptions` (line 28) mengatur `voxel_size`, `world_height_m`, dan `atlas_tile_height`.
- `reconstruct_visual_hull` (line 87) mendukung 2–12 view, membangun SDF gabungan, lalu menghasilkan mesh via Naive Surface Nets.
- `reconstruct_visual_hull_glb` (line 390) mengemas mesh + atlas menjadi GLB.
- `prepare_keyed_cropped_rgba` (di `sdf_extrude.rs` line 407) hanya melakukan chroma-key otomatis jika keempat corner opaque; setelah itu crop ke bounding box alpha.
- Setiap view dinormalisasi tingginya (`px_to_m = world_h / crop_height`) dan dipusatkan secara horizontal berdasarkan bounding box crop.
- Atlas tekstur dipilih per triangle berdasarkan normal dan view direction, lalu dihaluskan.

Implikasi penting:

- **Alignment horizontal memakai center bounding box, bukan centerline tubuh.** Kalau basket ikut di crop, badan akan bergeser.
- **Tinggi view dinormalisasi per crop.** Kalau satu view punya ruang kosong lebih banyak di atas kepala, skala tubuh bisa berbeda.
- **Bayangan di lantai bisa ikut menjadi geometri** jika warnanya tidak ter-key.
- **Output statis.** Tidak ada skeleton, weights, atau animasi di GLB.

### 5.2 Cutout rig 2.5D

`aetheria-rig/src/cutout_rig.rs`:

- `CutoutRigSpec` (line 37) menyimpan `views`, `part_tree`, `skins`, dan `skin_presets`.
- `CutoutViewsSpec` (line 53) punya empat slot: `front`, `three_quarter`, `side`, `back`.
- `CutoutPartSpec` (line 76) mendukung `target` bone, `pivot`, `scale`, `offset`, `z_order`, `mask_layer`, `skin_bones`, `mirror_x`, dan `billboard`.
- `bind_cutout_rig` (line 273) membangun `cutout-rig.json` dari manifest slice + binding.
- Pemilihan view memakai `cos_facing` dengan threshold (line 540–549): back, side, three_quarter, front.

`aetheria-rig/src/cutout_slice.rs`:

- `slice_cutout_sheet` (line 298) memisahkan komponen yang terhubung, menghapus background, dan menulis `parts/part_XX.png` + `cutout-slices.json`.
- Ini **bukan semantic segmentation**. Satu view tubuh penuh yang menyatu akan menjadi satu part besar, bukan kepala/lengan/kaki.

Implikasi:

- Rig 2.5D bisa beranimasi tanpa mesh 3D.
- Untuk sheet ini, bagian tubuh harus dipisahkan manual atau dengan model segmentasi.
- Slot `three_quarter_back` belum ada; view 135° harus dipetakan ke `back`/`three_quarter` atau ditambahkan sebagai fitur baru.

### 5.3 Turnaround bake

`aetheria-rig/src/turnaround_bake.rs`:

- `TurnaroundBakeConfig` (line 31) mengatur frame count, ukuran tile, ortho, pitch, dan output.
- `bake_mesh_turnaround` (line 464) merender model 3D dari N sudut dengan kamera ortografis terkunci.
- `rig_studio` action `bake_turnaround` (line 1078) menerima `propPath`, `frameCount` 4–64, dan `renderTurnaround`.

Implikasi:

- Visual hull bisa di-bake menjadi atlas 8/16 sudut untuk pipeline 2.5D.
- Bake hanya membekukan **satu pose**. Untuk animasi, setiap frame animasi harus di-bake, atau gunakan model 3D langsung di runtime.

### 5.4 Image-to-3D sidecar

`aetheria-engine/src/tool/image_to_3d.rs`:

- `execute_image_to_3d` (line 70) mengirim gambar ke endpoint `AETHERIA_IMAGE_TO_3D_URL` atau `sidecarUrl`.
- Endpoint harus mengembalikan GLB binary atau `glbBase64`.
- Bisa langsung chain ke `bake_turnaround` (line 252–272).
- Tanpa sidecar, tool gagal dengan `[PERIKSA]` yang jujur.

Implikasi:

- Ini jalur kualitas tertinggi untuk satu gambar, tetapi bukan fitur lokal yang langsung tersedia.
- Model seperti Pixal3D, Hunyuan3D, atau TripoSR perlu dijalankan terpisah dan lisensinya diperiksa.
- Untuk sheet multi-view, model yang mendukung multi-view (mis. Pixal3D MV) lebih cocok daripada model satu gambar.

### 5.5 Rigging dan animasi

- `auto_weight.rs`: `compute_auto_skin_weights` (line 46) dan `skin_mesh_dqs_general` (line 120). Ini menghitung weights dan melakukan DQS **jika skeleton dan mesh sudah ada**.
- `gltf_actor.rs`: `emit_gltf_actor` (line 374) merender aktor GLB/VRM yang sudah punya skin; ada retarget `WorldSkeleton` ke VRM/Mixamo (line 175).
- `gltf_clip_retarget.rs`: `retarget_gltf_clip_to_target` (line 215) memindahkan clip eksternal ke target rig.
- **Tidak ada auto-skeleton** dari mesh mentah. Ini gap utama.

### 5.6 Ringkasan gap

| Kebutuhan | Status di Aetheria | Dampak |
|---|---|---|
| Crop sheet per view + alignment | Belum ada | Input visual hull masih manual |
| Semantic part segmentation | Belum ada | Cutout 2.5D butuh potong manual |
| Visual hull multi-view | Ada | Mesh statis, belum rigged |
| Auto-skeleton dari mesh | Belum ada | Rigging harus di Blender/UniRig |
| Auto weights | Ada, butuh skeleton | Setengah jalan |
| Retarget animasi ke rig | Ada | Bisa memakai BVH/glTF clip |
| Texture inpainting view belakang | Belum ada | Sisi 225°–315° bisa stretch |
| Slot `three_quarter_back` | Belum ada | Sheet 5 view tidak sepenuhnya terpakai |
| Ekspresi 3/4 | Belum ada | Texture wajah 3/4 terbatas |

---

## 6. Tiga jalur yang realistis

### 6.1 Jalur A — 2.5D cutout

**Cocok untuk:** animasi cepat, film 2D, gaya anime yang tidak butuh kamera 360° kontinu.

**Pipeline:**

```text
sheet
  → crop 5 view
  → hapus background
  → pisahkan bagian tubuh per view (manual/SAM)
  → cutout_slice per view
  → cutout_bind per view (front/three_quarter/side/back)
  → partTree + skins + skinPresets
  → rig-film.json
  → preview / qa / render
```

**Kelebihan:**

- Tidak perlu mesh 3D atau auto-rig.
- Bisa langsung beranimasi dengan control rig yang sudah ada.
- Ekspresi wajah bisa menjadi skin/texture swap.
- Basket dan wheat bisa menjadi attachment terpisah.

**Kekurangan:**

- Hanya empat slot view; 3/4 back belum didukung.
- Rotasi diskret, bisa pop saat view berganti.
- Bagian tubuh harus dipisah manual; `cutout_slice` bukan semantic segmentation.
- Bukan 360° kontinu.

**Kapan dipilih:** target utama adalah animasi 2D/2.5D dan waktu produksi lebih penting daripada kamera bebas.

### 6.2 Jalur B — Visual hull + rig manual

**Cocok untuk:** karakter 3D yang bisa diputar 360° dan berartikulasi, dengan toleransi cleanup.

**Pipeline:**

```text
sheet
  → crop 5 view body-only
  → hapus background + bayangan
  → normalisasi tinggi, kaki, centerline
  → mirror body untuk sisi 225°–315°
  → visual_hull → GLB statis
  → Blender / Rigify / Mixamo / UniRig
  → skin weights + QA deformasi
  → export GLB/VRM
  → rig-film.json / gltf_actor / retarget
```

**Kelebihan:**

- Geometri 360° yang konsisten dengan siluet.
- Tidak memerlukan model generatif.
- Bisa di-bake menjadi atlas 8/16 sudut.
- Aetheria sudah punya renderer dan retarget untuk GLB/VRM.

**Kekurangan:**

- Visual hull over-estimate volume; celah lengan–badan, rambut, dan pegangan basket bisa tertutup.
- Output statis; rigging manual adalah langkah besar.
- Tekstur sisi 225°–315° tidak ada; perlu mirroring/inpainting.
- Mesh hasil voxel perlu retopology untuk deformasi bagus.
- Pose sheet tidak T-pose; lengan dekat badan.

**Kapan dipilih:** target adalah 3D 360° dan ada waktu/keahlian untuk rigging.

### 6.3 Jalur C — Image-to-3D + rig

**Cocok untuk:** kualitas mesh organik terbaik, dengan akses GPU/model eksternal.

**Pipeline:**

```text
sheet (front, atau multi-view jika model mendukung)
  → sidecar Pixal3D / Hunyuan3D / TripoSR
  → GLB bertesktur
  → Blender / UniRig
  → export GLB/VRM
  → animasi di Aetheria
```

**Kelebihan:**

- Mesh organik lebih baik daripada visual hull.
- Model 2025–2026 bisa menghasilkan tekstur PBR.
- Multi-view model bisa memakai side/back sebagai kondisi.

**Kekurangan:**

- Butuh service/GPU dan setup.
- Lisensi model dan bobot harus diperiksa.
- Masih perlu rigging.
- Hasil bisa halusinasi pada bagian yang tidak terlihat.

**Kapan dipilih:** kualitas visual lebih penting daripada biaya dan kompleksitas.

### 6.4 Perbandingan

| Aspek | A. 2.5D cutout | B. Visual hull + rig | C. Image-to-3D + rig |
|---|---|---|---|
| Input | 5 view + potongan manual | 5 view body-only | 1–5 view |
| Mesh 3D | Tidak | Ya, kasar | Ya, lebih halus |
| Artikulasi | Ya, 2.5D | Ya, setelah rig | Ya, setelah rig |
| Rotasi | 4 view diskret | 360° kontinu | 360° kontinu |
| Rigging | Tidak perlu mesh | Manual/UniRig | Manual/UniRig |
| Waktu | Cepat | Sedang–lama | Lama |
| Biaya | Rendah | Sedang | GPU/service |
| Kualitas | Bergantung potongan | Kasar–sedang | Sedang–tinggi |
| Risiko utama | Pop antar view | Mesh menyatu, tekstur bolong | Lisensi, halusinasi |

### 6.5 Rekomendasi

Untuk sheet ini:

1. **Jika targetnya animasi cepat:** jalur A, tetapi siapkan potongan tubuh manual.
2. **Jika targetnya 360°:** jalur B, dengan body-only mask dan mirroring.
3. **Jika targetnya kualitas:** jalur C, dengan model multi-view dan rig manual.

Jangan memulai dari jalur B/C tanpa menyiapkan view yang bersih. Input yang salah akan menghasilkan mesh yang salah, dan rigging tidak bisa menyelamatkan geometri yang kacau.

---

## 7. Pipeline yang disarankan

### 7.1 Fase 0 — Persiapan aset

Ini fase yang paling menentukan dan paling sering dilewatkan.

**Langkah:**

1. **Crop lima view tubuh** dari sheet. Buang label, judul, dan elemen dekoratif.
2. **Hapus background** menjadi alpha transparan. Jika background solid, chroma-key bisa dipakai; jika ilustrasi, gunakan mask manual atau model segmentasi.
3. **Hapus bayangan lantai.** Bayangan akan menjadi geometri jika ikut ter-key.
4. **Samakan tinggi tubuh** dari telapak kaki ke atas kepala (bukan tinggi crop).
5. **Samakan baseline kaki** pada satu garis horizontal.
6. **Samakan centerline tubuh** (bukan center bounding box). Ini penting karena basket menggeser bounding box.
7. **Keluarkan basket dan wheat** dari silhouette tubuh. Rekonstruksi tubuh saja; basket menjadi prop terpisah.
8. **Pastikan pose konsisten.** Kelima view harus pose yang sama. Jika lengan berubah posisi, hull akan menggabungkan dua pose.
9. **Pertimbangkan T-pose/A-pose.** Untuk rigging, pose netral dengan lengan terbuka jauh lebih baik. Sheet ini pose-nya santai; lengan dekat badan.

**Output yang diharapkan:**

```text
characters/farmer/
  sheet.png
  views/
    front.png
    three_quarter_front.png
    side.png
    three_quarter_back.png
    back.png
  masks/
    front.png
    ...
  views.json
  props/
    basket.png
    wheat.png
```

`views.json` minimal berisi:

```json
{
  "character": "farmer",
  "bodyHeightPx": 1024,
  "feetBaselineY": 1180,
  "views": [
    { "name": "front", "angleDeg": 0, "image": "views/front.png", "mask": "masks/front.png" },
    { "name": "three_quarter_front", "angleDeg": 45, "image": "views/three_quarter_front.png", "mask": "masks/three_quarter_front.png" },
    { "name": "side", "angleDeg": 90, "image": "views/side.png", "mask": "masks/side.png" },
    { "name": "three_quarter_back", "angleDeg": 135, "image": "views/three_quarter_back.png", "mask": "masks/three_quarter_back.png" },
    { "name": "back", "angleDeg": 180, "image": "views/back.png", "mask": "masks/back.png" }
  ]
}
```

### 7.2 Fase 1 — Visual hull body

Gunakan lima view body-only, lalu tambahkan mirror body untuk sisi 225°–315°.

**Contoh argumen `rig_studio`:**

```json
{
  "action": "visual_hull",
  "views": [
    { "angleDeg": 0,   "imagePath": "characters/farmer/views/front.png" },
    { "angleDeg": 45,  "imagePath": "characters/farmer/views/three_quarter_front.png" },
    { "angleDeg": 90,  "imagePath": "characters/farmer/views/side.png" },
    { "angleDeg": 135, "imagePath": "characters/farmer/views/three_quarter_back.png" },
    { "angleDeg": 180, "imagePath": "characters/farmer/views/back.png" },
    { "angleDeg": 225, "imagePath": "characters/farmer/views/three_quarter_back_mirror.png" },
    { "angleDeg": 270, "imagePath": "characters/farmer/views/side_mirror.png" },
    { "angleDeg": 315, "imagePath": "characters/farmer/views/three_quarter_front_mirror.png" }
  ],
  "outputPath": "characters/farmer/farmer_body_hull.glb",
  "voxelSize": 0.025,
  "renderTurnaround": true
}
```

Catatan:

- Mirror hanya untuk body. Jangan sertakan basket di gambar mirror.
- Kalau tubuh tidak simetris (mis. rambut atau lipatan baju), mirror akan menghasilkan sisi yang salah. Terima sebagai aproksimasi atau tambah view asli.
- `voxelSize` 0.02–0.03 untuk karakter sekitar 1,6 m. Lebih kecil = lebih detail, tetapi lebih berat.
- `renderTurnaround: true` menghasilkan preview dan QA; periksa apakah mesh gepeng, berlapis, atau berlubang.

**QA awal:**

- Apakah mesh terlihat seperti karakter dari 8 sudut?
- Apakah lengan terpisah dari torso?
- Apakah ada lubang di rambut, ketiak, atau bawah celana?
- Apakah tekstur belakang konsisten atau stretch?
- Apakah tinggi dan posisi kaki stabil?

### 7.3 Fase 2 — Rigging

Ini langkah yang belum dimiliki Aetheria secara otomatis.

**Opsi:**

1. **Blender + Rigify** — paling fleksibel; butuh waktu dan keahlian.
2. **Mixamo** — auto-rig untuk humanoid; butuh mesh T-pose dan koneksi internet.
3. **UniRig** — auto-rig berbasis model; kualitas tergantung mesh; cek lisensi.
4. **Manual** — rig dari template humanoid, weight paint, dan cleanup.

**Langkah umum:**

1. Import GLB hull ke Blender.
2. Retopology atau cleanup mesh; hull voxel terlalu padat dan tidak punya edge loop.
3. Tambah armature humanoid; sejajarkan bone ke mesh.
4. Weight paint otomatis, lalu perbaiki area lengan, ketiak, pinggang, dan rambut.
5. Uji deformasi: angkat tangan, tekuk siku, tekuk lutut, putar kepala.
6. Export GLB/VRM dengan skin dan material.
7. Validasi di Aetheria: load aktor, retarget clip, render preview.

**Yang perlu dijaga:**

- Nama bone humanoid yang dikenali Aetheria (VRM/Mixamo/Rigify).
- Normalisasi weights (total 1.0, maksimal 4 influence).
- Tidak ada vertex tanpa weight.
- Tidak ada inverted normal.
- Skala dan orientasi sumbu sesuai konvensi GLB.

### 7.4 Fase 3 — Animasi di Aetheria

Setelah rigged GLB/VRM tersedia:

1. Daftarkan aktor di `rig-film.json` dengan path GLB/VRM.
2. Gunakan `rig_studio(action="preview")` untuk melihat pose.
3. Retarget BVH atau glTF clip yang sudah ada.
4. Gunakan `rig_studio(action="qa")` untuk cek foot lock dan contact.
5. Render MP4 atau bake turnaround untuk output sprite.

Untuk output 2.5D:

- Bake pose netral menjadi atlas 8/16 sudut.
- Atau render frame animasi per sudut, lalu susun atlas.
- Gunakan `AM.pickTurnaroundFrame` di runtime web untuk memilih sudut terdekat.

### 7.5 Alternatif — 2.5D cutout

Jika targetnya animasi cepat:

1. Crop lima view.
2. Pisahkan bagian tubuh per view. `cutout_slice` hanya memisahkan komponen terhubung; untuk satu tubuh utuh, potong manual atau pakai SAM.
3. Jalankan `cutout_slice` per view.
4. Jalankan `cutout_bind` per view:

```json
{
  "action": "cutout_bind",
  "characterDir": "characters/farmer",
  "name": "Farmer",
  "proportions": "anime",
  "view": "front",
  "bindings": {
    "1": "Head",
    "2": "SpineUpper",
    "3": "UpperArmL",
    "4": "ForeArmL",
    "5": "ThighL",
    "6": "ShinL",
    "7": "FootL"
  }
}
```

5. Ulangi untuk `three_quarter`, `side`, dan `back`.
6. Tambahkan `partTree`, `skins`, dan `skinPresets` untuk ekspresi/outfit.
7. Animasi lewat `rig-film.json`.

**Batas:** empat slot view; 3/4 back belum ada. View swap memakai threshold `cos_facing`; transisi bisa pop.

### 7.6 Pohon keputusan

```text
Apakah target utama animasi 2D/2.5D?
├─ Ya → cutout 2.5D (jalur A)
│        ├─ butuh 5 view? → tambah slot three_quarter_back
│        └─ butuh ekspresi? → skin/texture swap
└─ Tidak (butuh 3D)
   ├─ Punya GPU/model image-to-3D?
   │  ├─ Ya → image-to-3D + rig (jalur C)
   │  └─ Tidak → visual hull + rig manual (jalur B)
   └─ Punya waktu rigging?
      ├─ Ya → Blender/Rigify/UniRig
      └─ Tidak → cutout 2.5D sebagai stopgap
```

---

## 8. Detail teknis yang menentukan hasil

### 8.1 Cakupan view dan mirroring

Lima view hanya menutupi 180°. Untuk hull 360°, sisi 225°–315° harus dicerminkan atau ditambah. Mirroring body biasanya cukup untuk karakter simetris, tetapi:

- basket ada di satu sisi;
- rambut dan lipatan baju bisa asimetris;
- sepatu dan aksesori bisa berbeda.

Solusi: mirror body-only, prop terpisah, dan terima aproksimasi pada sisi yang tidak terlihat.

### 8.2 Alignment dan normalisasi

`visual_hull` menormalisasi tinggi per crop dan memusatkan horizontal per bounding box. Ini berarti:

- Crop harus tight ke tubuh, bukan ke seluruh sel sheet.
- Basket harus dihapus dari crop body.
- Baseline kaki harus sama.
- Tinggi tubuh harus sama; jangan biarkan rambut/aksesori mengubah tinggi crop.
- Centerline tubuh harus sama; jangan mengandalkan center bounding box.

Jika alignment salah, mesh akan gepeng, miring, atau berlapis.

### 8.3 Background dan bayangan

- Background solid bisa di-key otomatis jika keempat corner opaque.
- Background ilustrasi/gradien bisa gagal; gunakan mask manual.
- Bayangan lantai harus dihapus; jika tidak, hull akan punya alas.
- Garis tepi dan anti-aliasing bisa menghasilkan fringe; gunakan alpha yang bersih.

### 8.4 Konsistensi pose

Visual hull mengasumsikan objek yang sama dari berbagai sudut. Jika pose berubah antar view, hull akan menggabungkan dua pose. Sheet ini pose-nya hampir sama, tetapi lengan dan basket bisa bergeser. Untuk rigging, T-pose/A-pose lebih baik.

### 8.5 Siluet dan cekungan

Visual hull selalu over-estimate volume. Yang hilang:

- celah antara lengan dan torso;
- bawah rok/celana;
- sela rambut;
- pegangan basket;
- lipatan kain.

Semakin dekat lengan ke tubuh, semakin besar kemungkinan menyatu. View 3/4 membantu, tetapi tidak menghilangkan masalah.

### 8.6 Tekstur dan atlas

Atlas memilih view berdasarkan normal. Untuk permukaan yang menghadap 225°–315°, tidak ada view asli. Yang terjadi:

- tekstur stretch dari view terdekat;
- jahitan antar view;
- warna tidak konsisten;
- detail wajah/punggung hilang.

Solusi: mirror view, inpainting klasik, atau cat manual.

### 8.7 Ekspresi dan 3/4

Delapan ekspresi di sheet hanya tampak depan. Untuk 3D:

- gunakan sebagai texture swap untuk wajah depan;
- untuk 3/4, perlu texture tambahan atau blend shape;
- untuk close-up, texture swap bisa cukup;
- untuk animasi wajah penuh, rig wajah/blend shape lebih baik.

### 8.8 Pose aksi

Pose aksi (walk, run, hand-to-forehead, sit, crouch) bukan input multi-view. Mereka adalah:

- referensi animasi;
- key pose untuk cutout;
- target pose untuk rig;
- bukti rentang gerak karakter.

Jangan memasukkan pose aksi ke hull bersama view tubuh.

### 8.9 Skala dan proporsi

Pastikan semua view memakai skala tubuh yang sama. Jika satu view lebih besar, hull akan punya bagian yang membengkak. Gunakan tinggi tubuh (kaki ke kepala) sebagai acuan, bukan tinggi gambar.

### 8.10 Performa dan ukuran

- Hull voxel bisa menghasilkan puluhan ribu triangle.
- Atlas 5–8 view bisa beberapa MB.
- Rigged GLB/VRM menambah bone, weights, dan material.
- Bake atlas 8/16 sudut menambah ukuran, tetapi runtime lebih ringan.
- Untuk film, GLB/VRM real-time lebih fleksibel; untuk sprite, bake lebih deterministik.

---

## 9. Gap dan rencana implementasi

### 9.1 P0 — `sheet_split`

**Masalah:** input visual hull masih manual; crop, background, alignment, dan metadata view belum otomatis.

**Lingkup:**

- Deteksi kolom view tubuh dari sheet (mis. proyeksi background).
- Crop tiap view; hapus label dan dekorasi.
- Hapus background dan bayangan; hasilkan alpha mask.
- Normalisasi tinggi tubuh, baseline kaki, dan centerline.
- Pisahkan prop (basket/wheat) dari body.
- Tulis `views.json` dengan angle, bbox, tinggi, dan baseline.
- CLI/tool action `rig_studio(action="sheet_split")` atau modul `aetheria-rig/src/sheet_split.rs`.

**Acceptance:**

- Lima view terekstrak dari sheet contoh.
- Variasi tinggi body < 1%.
- Baseline kaki < 1 px.
- Tidak ada label/background di output.
- `views.json` valid dan bisa dibaca `visual_hull`.

**Risiko:** sheet dengan layout tidak seragam, background ilustrasi, atau view yang saling menempel. Perlu fallback manual.

### 9.2 P1 — Visual hull body-only + mirroring + QA

**Lingkup:**

- Body-only mask; prop terpisah.
- Mirror view untuk 225°–315°.
- `visual_hull` dengan 8 view.
- QA siluet per view, watertight, triangle count, atlas coverage.
- Preview turnaround 8 sudut.

**Acceptance:**

- Hull bisa dirender dari 8 sudut tanpa lubang besar.
- Lengan terpisah dari torso pada pose sheet.
- Basket tidak ikut menjadi geometri tubuh.
- QA melaporkan view yang bermasalah.

### 9.3 P2 — Rig bridge

**Lingkup:**

- Ekspor hull + template humanoid ke Blender, atau integrasi UniRig.
- Auto weights + cleanup.
- Export GLB/VRM.
- Validasi di Aetheria: load, retarget, preview.

**Acceptance:**

- GLB/VRM punya skeleton humanoid dan weights normalized.
- Deformasi dasar (angkat tangan, tekuk siku/lutut, putar kepala) tidak rusak.
- Aetheria bisa memuat dan meretarget clip.
- QA foot lock dan interpenetrasi lulus.

**Catatan:** ini bukan pekerjaan kecil. Jika tujuan hanya animasi 2D, jalur cutout lebih murah.

### 9.4 P3 — Cutout 5 view + ekspresi

**Lingkup:**

- Tambah slot `three_quarter_back` ke `CutoutViewsSpec`.
- Perbaiki threshold view swap untuk 5 view.
- Ekspresi sebagai `skins`/`skinPresets`.
- QA transisi view.

**Acceptance:**

- Lima view bisa dipakai tanpa mapping manual.
- Transisi view tidak pop parah.
- Ekspresi bisa diganti saat runtime.
- `cutout-rig.json` valid.

### 9.5 Urutan dan estimasi

| Tahap | Estimasi | Risiko | Ketergantungan |
|---|---|---|---|
| P0 `sheet_split` | Kecil–sedang | Layout sheet tidak seragam | Tidak ada |
| P1 hull + mirror + QA | Sedang | Mesh menyatu, tekstur stretch | P0 |
| P2 rig bridge | Besar | Kualitas auto-rig, lisensi | P1 |
| P3 cutout 5 view | Kecil–sedang | Pop transisi | Tidak ada |

Urutan yang disarankan: P0 → P1 → P2. P3 bisa paralel jika target 2.5D.

---

## 10. QA dan acceptance

### 10.1 Geometri

- Watertight: tidak ada lubang terbuka.
- Normal: tidak ada inverted normal.
- Silhouette IoU per view: bandingkan render ortho dengan mask input.
- Triangle count: batas sesuai target (mis. < 100k untuk real-time).
- AABB dan skala: tinggi karakter konsisten.
- Pivot kaki: tidak bergeser antar frame.

### 10.2 Tekstur

- Atlas coverage: tidak ada area UV yang kosong.
- Seam: jahitan antar view tidak terlihat parah.
- View coverage: setiap sudut punya view terdekat.
- Warna: konsisten dengan sheet.
- Resolusi: cukup untuk close-up.

### 10.3 Rig

- Jumlah bone humanoid lengkap.
- Weights normalized (total 1.0).
- Maksimal 4 influence per vertex.
- Tidak ada vertex tanpa weight.
- Deformasi dasar lulus.
- Foot lock dan contact tidak melayang.

### 10.4 Animasi

- Determinisme: input sama → output sama.
- Tidak ada interpenetrasi parah.
- Retarget clip berjalan.
- Loop seam halus.
- Event/footstep sinkron (jika ada).

### 10.5 Output

- GLB valid (validator).
- Ukuran file sesuai target.
- Runtime FPS sesuai target.
- Metadata/provenance tercatat.
- Tidak ada dependensi model eksternal yang tidak terdokumentasi.

### 10.6 Matriks uji untuk sheet ini

| Uji | Alat | Lulus jika |
|---|---|---|
| Ekstraksi 5 view | `sheet_split` | 5 file + mask + `views.json` |
| Hull 8 view | `visual_hull` | Render 8 sudut tanpa lubang besar |
| Silhouette IoU | QA render vs mask | IoU > 0.85 per view |
| Rig dasar | Blender/Aetheria | Deformasi lengan/lutut/kepala wajar |
| Retarget | `gltf_clip_retarget` | Clip berjalan tanpa error |
| Bake | `bake_turnaround` | Atlas + QA metrics valid |

---

## 11. Risiko dan keputusan terbuka

### 11.1 Risiko

| Risiko | Dampak | Mitigasi |
|---|---|---|
| Sheet bukan T-pose | Lengan menyatu, weights buruk | T-pose sheet atau cleanup manual |
| View tidak konsisten | Hull gepeng/berlapis | Alignment, pilih view terbaik, redraw |
| Basket ikut hull | Geometri salah, rig kacau | Body-only mask, prop terpisah |
| Background/bayangan | Hull punya alas | Mask manual, hapus bayangan |
| 225°–315° kosong | Tekstur stretch | Mirror body, inpainting, tambah view |
| Auto-rig buruk | Deformasi rusak | Rig manual, UniRig + cleanup |
| Lisensi model | Tidak boleh didistribusikan | Review lisensi bobot/kode |
| GPU terbatas | Image-to-3D tidak jalan | Visual hull non-AI |
| Ekspresi 3/4 | Wajah tidak konsisten | Texture tambahan/blend shape |
| Ekspektasi 360° | Kecewa | Klaim tier yang jujur |

### 11.2 Keputusan terbuka

1. **Target utama:** 2.5D cutout atau 3D rigged?
2. **Rigging:** Blender manual, Mixamo, UniRig, atau model lain?
3. **Image-to-3D:** pakai sidecar/model apa, dan apakah lisensinya aman?
4. **T-pose:** apakah akan membuat sheet T-pose baru, atau membersihkan pose yang ada?
5. **View tambahan:** apakah akan menambah 225°/270°/315° asli?
6. **Ekspresi:** texture swap atau blend shape?
7. **Output:** GLB/VRM real-time atau atlas bake?

### 11.3 Rekomendasi keputusan

- **Ya** membuat `sheet_split` sebelum menyentuh hull.
- **Ya** memisahkan basket/wheat dari body.
- **Ya** memakai mirror body untuk sisi yang tidak terlihat, dengan catatan asimetri.
- **Tidak** mengklaim 360° penuh dari lima view tanpa mirroring.
- **Tidak** mengandalkan auto-rig tanpa QA.
- **Ya** menyiapkan T-pose jika targetnya rig 3D produksi.

---

## 12. Referensi

### 12.1 Source code Aetheria

- `core/aetheria-rig/src/visual_hull.rs` — `VisualHullView` (19), `VisualHullOptions` (28), `reconstruct_visual_hull` (87), `reconstruct_visual_hull_glb` (390).
- `core/aetheria-rig/src/cutout_rig.rs` — `CutoutRigSpec` (37), `CutoutViewsSpec` (53), `CutoutPartSpec` (76), `bind_cutout_rig` (273), view swap (540–549).
- `core/aetheria-rig/src/cutout_slice.rs` — `slice_cutout_sheet` (298).
- `core/aetheria-rig/src/turnaround_bake.rs` — `TurnaroundBakeConfig` (31), `bake_mesh_turnaround` (464).
- `core/aetheria-rig/src/auto_weight.rs` — `compute_auto_skin_weights` (46), `skin_mesh_dqs_general` (120).
- `core/aetheria-rig/src/gltf_actor.rs` — `emit_gltf_actor` (374), retarget (175).
- `core/aetheria-rig/src/gltf_clip_retarget.rs` — `retarget_gltf_clip_to_target` (215).
- `core/aetheria-rig/src/sdf_extrude.rs` — `prepare_keyed_cropped_rgba` (407), `extrude_rgba_image` (472).
- `core/aetheria-rig/src/camera_fit.rs` — `camera_basis_from_yaw_pitch` (122).
- `core/aetheria-engine/src/tool/rig_studio.rs` — action list (27), `cutout_slice` (464), `cutout_bind` (579), `execute_visual_hull` (894), `execute_bake_turnaround` (1078).
- `core/aetheria-engine/src/tool/image_to_3d.rs` — `execute_image_to_3d` (70), sidecar URL (120–140), bake chain (252–272).

### 12.2 Dokumen Aetheria

- `docs/architecture/raster-360/RASTER-TO-360-RESEARCH.md` — riset raster → 360°.
- `docs/architecture/raster-360/RASTER-TO-360-IMPLEMENTATION-REPORT.md` — implementasi F0–F3.
- `docs/references/spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md` — playback/`AnimationState`.
- `docs/architecture/gerak/README.md` — roadmap gerak.
- `docs/architecture/gerak/UNIVERSAL-MOTION-SPEC.md` — kontrak Universal Motion.

### 12.3 Alat eksternal

- Blender + Rigify — modeling, retopology, rigging, weight paint.
- Mixamo — auto-rig humanoid dan clip.
- UniRig — auto-rig mesh; cek lisensi dan kualitas.
- CharacterGen — pipeline karakter anime dari satu gambar; referensi riset.
- Pixal3D / TRELLIS.2 / Hunyuan3D-2.1 / TripoSR — image-to-3D; cek lisensi bobot.
- Visual hull / shape-from-silhouette — literatur klasik rekonstruksi multi-view.

### 12.4 Catatan akses

Dokumen dan source code diakses pada 2026-12-03. Tidak ada model eksternal yang dijalankan. Lisensi dan kualitas model harus diverifikasi sebelum dipakai.

---

## 13. Lampiran

### 13.1 Checklist

- [ ] Simpan sheet ke workspace, mis. `characters/farmer/sheet.png`.
- [ ] Crop lima view tubuh; buang label.
- [ ] Hapus background dan bayangan.
- [ ] Samakan tinggi tubuh, baseline kaki, dan centerline.
- [ ] Pisahkan basket/wheat dari body.
- [ ] Pastikan pose konsisten; pertimbangkan T-pose.
- [ ] Jalankan `sheet_split` (setelah tersedia) atau crop manual.
- [ ] Jalankan `visual_hull` body-only + mirror.
- [ ] Periksa preview 8 sudut.
- [ ] Rig di Blender/UniRig; uji deformasi.
- [ ] Export GLB/VRM; validasi di Aetheria.
- [ ] Retarget clip; preview/qa.
- [ ] Bake turnaround jika target sprite.
- [ ] Catat provenance dan lisensi.

### 13.2 Contoh `visual_hull`

```json
{
  "action": "visual_hull",
  "views": [
    { "angleDeg": 0, "imagePath": "characters/farmer/views/front.png" },
    { "angleDeg": 45, "imagePath": "characters/farmer/views/three_quarter_front.png" },
    { "angleDeg": 90, "imagePath": "characters/farmer/views/side.png" },
    { "angleDeg": 135, "imagePath": "characters/farmer/views/three_quarter_back.png" },
    { "angleDeg": 180, "imagePath": "characters/farmer/views/back.png" }
  ],
  "outputPath": "characters/farmer/farmer_body_hull.glb",
  "voxelSize": 0.025,
  "renderTurnaround": true
}
```

### 13.3 Contoh `cutout_bind`

```json
{
  "action": "cutout_bind",
  "characterDir": "characters/farmer",
  "name": "Farmer",
  "proportions": "anime",
  "view": "front",
  "bindings": [
    { "part": "1", "target": "Head" },
    { "part": "2", "target": "SpineUpper" },
    { "part": "3", "target": "UpperArmL", "skinBones": ["UpperArmL", "ForeArmL"] },
    { "part": "4", "target": "UpperArmR", "skinBones": ["UpperArmR", "ForeArmR"] },
    { "part": "5", "target": "ThighL", "skinBones": ["ThighL", "ShinL"] },
    { "part": "6", "target": "ThighR", "skinBones": ["ThighR", "ShinR"] }
  ]
}
```

### 13.4 Peta bukti

| Klaim | Bukti |
|---|---|
| Visual hull mendukung 2–12 view | `visual_hull.rs` line 91–95 |
| Visual hull menormalisasi tinggi dan crop | `visual_hull.rs` line 102–108 |
| Visual hull memakai atlas proyeksi normal | `visual_hull.rs` line 294–365 |
| Cutout punya 4 slot view | `cutout_rig.rs` line 53–62 |
| Cutout memilih view via `cos_facing` | `cutout_rig.rs` line 540–549 |
| `cutout_slice` hanya memisahkan komponen | `cutout_slice.rs` line 298 |
| `cutout_bind` menulis `cutout-rig.json` | `rig_studio.rs` line 579–609 |
| `bake_turnaround` 4–64 sudut | `rig_studio.rs` line 1078+; `turnaround_bake.rs` line 464 |
| Image-to-3D butuh sidecar | `image_to_3d.rs` line 120–140 |
| Auto weights butuh skeleton | `auto_weight.rs` line 46 |
| Retarget clip ke rig | `gltf_clip_retarget.rs` line 215 |
| Belum ada auto-skeleton | audit source; tidak ada fungsi auto-rig |

### 13.5 Glosarium

- **Alpha mask:** kanal transparansi yang memisahkan objek dari background.
- **Bake:** render model 3D menjadi gambar/atlas.
- **Centerline:** garis vertikal tengah tubuh.
- **Hull:** volume perkiraan dari irisan siluet.
- **Mirroring:** mencerminkan view untuk menutup sisi yang tidak ada.
- **Retarget:** memindahkan animasi dari satu skeleton ke skeleton lain.
- **Rig:** skeleton + kontrol untuk menggerakkan mesh.
- **Skin weights:** bobot bone per vertex.
- **T-pose:** pose netral dengan lengan horizontal.
- **Visual hull:** rekonstruksi bentuk dari siluet multi-view.

---

**Akhir laporan.** Dokumen ini adalah proposal riset; belum ada implementasi `sheet_split`, auto-rig, atau eksekusi pada sheet contoh.
