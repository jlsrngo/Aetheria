# Karakter Raster → Rotasi 360°: Laporan Riset, Batas Informasi, dan Rekomendasi Arsitektur

**Status:** laporan riset dan rekomendasi. **Bukan** laporan fitur tersedia dan **bukan** rencana yang sudah disetujui.
**Tanggal:** 2026-12-03
**Baseline kode:** `c218b8e` (`main`, 2026-12-03) **plus perubahan working tree yang belum di-commit** pada `core/` (antara lain `rig_studio.rs`, `sdf_extrude.rs`, `cutout_slice.rs`, `raster_vectorize.rs`, `stage.rs`). Line number mengacu pada working tree saat dokumen ditulis dan dapat bergeser setelah perubahan di-commit.
**Lingkup:** pipeline raster/2.5D Aetheria, perilaku Chickxel, opsi rekonstruksi non-AI, dan model image-to-3D non-LLM.
**Metode:** pembacaan source code, README/model card proyek eksternal, dan arsip `FEATURES.md` Chickxel. **Tidak ada model image-to-3D yang dijalankan** untuk laporan ini; semua klaim kualitas model bersifat literatur, bukan hasil benchmark lokal.

> Dokumen ini menjawab satu pertanyaan: *setelah gambar dirasterisasi, bagaimana karakter bisa diputar 360° tanpa hasilnya pecah?* Jawaban singkatnya: representasinya harus diubah menjadi 3D atau multi-view. Raster tunggal tidak menyimpan sisi belakang, sehingga tidak ada algoritma — AI maupun non-AI — yang bisa merekonstruksinya secara eksak tanpa menambah asumsi atau informasi.

**Daftar isi:** [Ringkasan](#1-ringkasan-eksekutif) · [Batas informasi](#2-definisi-masalah-dan-batas-informasi) · [Kondisi Aetheria](#3-kondisi-aetheria-saat-ini) · [Chickxel](#4-chickxel-apa-yang-sebenarnya-dilakukan) · [Opsi non-AI](#5-opsi-non-ai-mesin-sendiri-tanpa-model-generatif) · [Model non-LLM](#6-opsi-berbasis-model-non-llm) · [Rekomendasi](#7-rekomendasi-arsitektur) · [Desain bake](#8-desain-teknis-bake-n-sudut) · [Rencana kerja](#9-gap-implementasi-dan-rencana-kerja) · [Risiko & lisensi](#10-risiko-biaya-dan-lisensi) · [Keputusan terbuka](#11-keputusan-yang-masih-terbuka) · [Referensi](#12-referensi) · [Lampiran](#13-lampiran)

---

## 1. Ringkasan eksekutif

1. **Raster tunggal tidak cukup secara informasi.** Satu gambar adalah proyeksi 2D; jumlah bentuk 3D yang konsisten dengannya tak terhingga (*bas-relief ambiguity*). Sisi belakang, ketebalan, dan tekstur yang tidak terlihat tidak ada di data.
2. **Chickxel tidak melakukan "raster → 360°".** Chickxel mengimpor model 3D (glTF/GLB/OBJ/FBX), merender turnaround N frame dengan framing terkunci, lalu mengekspor sprite sheet. Ini tool produksi sprite, bukan generator 3D dari satu gambar.
3. **Aetheria sudah punya mesin 360° untuk aset 3D.** Renderer wgpu, impor VRM/GLB, contoh 8 sudut (`vrm_360_turnaround.rs`), dan test 8 sudut (`m5_creative_blueprint.rs`) sudah ada. Yang hilang adalah **jembatan raster → 3D** dan **bake atlas N sudut**.
4. **Jalur raster yang ada sekarang memang terbatas by design.** `CutoutViewsSpec` hanya punya `front` dan `side`; `renderTurnaround` hanya 4 sudut tetap (0/90/180/270); `sdf_extrude` menghasilkan relief bertekstur depan. Ini cukup untuk prop, bukan karakter 360°.
5. **Rekomendasi utama:** gunakan 3D real-time bila aset sudah 3D; untuk raster, tambahkan jalur image-to-3D (model non-LLM) lalu bake 8/16 sudut; sediakan jalur non-AI multi-view (visual hull) sebagai alternatif yang dapat diklaim "tanpa model generatif"; dan jangan melabeli cutout 2.5D sebagai 360°.

---

## 2. Definisi masalah dan batas informasi

### 2.1 Apa yang dimaksud "tidak pecah"

Kriteria yang harus dipenuhi sebelum sebuah rotasi boleh disebut 360°:

| Kriteria | Gejala bila gagal |
|---|---|
| **Kontinuitas siluet** | Bentuk tubuh melompat saat sudut berubah; lengan/rambut menghilang. |
| **Kontinuitas tekstur** | Wajah/logo/garis pakaian melar, kabur, atau berpindah sisi. |
| **Konsistensi identitas** | Warna, proporsi, dan detail berubah antar sudut. |
| **Stabilitas pivot** | Karakter naik-turun atau bergeser saat diputar. |
| **Tidak ada artefak cermin** | Detail asimetris (bekas luka, tas, belahan rambut) muncul di sisi yang salah. |
| **Tidak ada popping** | Transisi antar frame terlihat sebagai lompatan, bukan rotasi. |

### 2.2 Kenapa satu raster tidak cukup

Sebuah gambar `I(x, y)` hanya memberi batasan pada warna yang terlihat dari satu arah. Kedalaman `z(x, y)`, permukaan yang menghadap menjauh, dan tekstur belakang adalah variabel bebas. Secara formal, ada tak terhingga volume 3D yang menghasilkan proyeksi yang sama persis.

Konsekuensinya:

- **Tidak ada solusi unik** tanpa prior. Algoritma apa pun harus menambahkan asumsi: simetri, template tubuh, permukaan halus, atau distribusi bentuk yang dipelajari.
- **Asumsi adalah model.** Model bisa ditulis tangan (template, simetri, smoothness) atau dilatih (neural network). "Tanpa model sama sekali" secara konsep tidak ada; yang bisa dipilih adalah *jenis* modelnya.
- **Informasi tidak bisa diciptakan dari nol.** Yang bisa dilakukan adalah menambah informasi (multi-view, 3D manual, scan) atau menurunkan ekspektasi (2.5D, 8 arah).

### 2.3 Spektrum representasi

| Representasi | Informasi yang dimiliki | Sudut yang benar | Jaminan | Risiko utama |
|---|---|---|---|---|
| Raster datar | 1 view | 1 | Tidak ada 3D | Gepeng saat diputar |
| Layer cutout 2.5D | 1–8 view | Terbatas/diskrity | Tiap view yang disediakan benar | Pop antar view; belakang tidak ada |
| Relief SDF (`sdf_extrude`) | 1 view + ekstrusi | Depan–3/4 | Sisi depan bagus | Sisi belakang hasil inferensi |
| Visual hull multi-view | 2–8 siluet | Ya (mesh) | Geometri konsisten dengan siluet | Cekungan hilang; tekstur belakang bolong |
| 3D hasil model generatif | 1 view + prior terlatih | Ya (mesh) | Bentuk 3D penuh | Halusinasi belakang; cacat di area tipis |
| 3D manual/scan | 3D penuh | Ya (mesh) | Eksak sesuai karya | Biaya artis/waktu |

---

## 3. Kondisi Aetheria saat ini

### 3.1 Pipeline raster yang ada

| Modul | Peran | Bukti |
|---|---|---|
| `core/aetheria-rig/src/raster_vectorize.rs` | Kuantisasi OKLab + vektorisasi SVG/PNG | Modul ada; dipakai pipeline raster |
| `core/aetheria-rig/src/cutout_slice.rs` | Pemotongan bagian 2.5D | Modul ada |
| `core/aetheria-rig/src/cutout_rig.rs` | Rig cutout dengan view depan/samping | `CutoutViewsSpec` baris 53–57 |
| `core/aetheria-rig/src/sdf_extrude.rs` | Raster → GLB bertekstur (relief) | `extrude_rgba_image` baris 322; `mesh_to_textured_glb` baris 546 |
| `core/aetheria-engine/src/tool/rig_studio.rs` | Aksi `sdf_extrude` + preview turnaround | Baris 70; 683–745 |
| `core/aetheria-engine/src/tool/generate_image.rs` | Preset gambar cutout/backdrop | Baris 37–38; 54–65 |

> **Catatan status:** `renderTurnaround` dan `sdf_extrude` termasuk perubahan working tree yang belum di-commit pada baseline `c218b8e`. Yang sudah ada di `HEAD` adalah pipeline cutout 2.5D dan kapabilitas renderer 3D; lihat §12.1.

### 3.2 Batas konkret

**a. Cutout hanya punya dua view.**

```rust
// core/aetheria-rig/src/cutout_rig.rs:53
pub struct CutoutViewsSpec {
    pub front: Vec<CutoutPartSpec>,
    pub side: Vec<CutoutPartSpec>,
}
```

Tidak ada `back`, tidak ada `three_quarter`. View swap terjadi saat kamera melihat profil lebih dari ~55°:

```rust
// core/aetheria-rig/src/cutout_rig.rs:527-531
// Multi-angle view swap when optional `side` view is provided and camera sees >55° side profile
let parts: &[CutoutPartSpec] = if !loaded.spec.views.side.is_empty() && cos_facing.abs() < 0.57 {
```

Dengan `cos_facing.abs() < 0.57`, view samping hanya dipakai di sekitar **55–125°** dan **235–305°**. Di rentang **125–235°** — termasuk 180° (punggung) — kondisi bernilai salah, sehingga sistem kembali memakai `front` tanpa mirror atau view belakang. Akibatnya karakter terlihat menghadap kamera justru saat seharusnya membelakangi; siluet berhenti berubah lalu melompat di batas 125°/235°.

| Rentang yaw relatif | View yang dipakai | Hasil |
|---|---|---|
| 0–55° | `front` | Benar |
| 55–125° | `side` | Profil |
| 125–235° | `front` | **Salah**: punggung menampilkan depan |
| 235–305° | `side` | Profil |
| 305–360° | `front` | Benar |

**b. Preview turnaround hanya 4 sudut tetap.**

```rust
// core/aetheria-engine/src/tool/rig_studio.rs:70
"renderTurnaround": { "type": "boolean", "description": "For `sdf_extrude`: render 4-angle (0, 90, 180, 270 deg) 360 turntable PNG frames ..." }
```

Implementasinya:

```rust
// core/aetheria-engine/src/tool/rig_studio.rs:695
let angles = [0.0f32, 90.0, 180.0, 270.0];
```

Kamera preview juga perspektif (`fov: 38.0`, `eye_pos: [0.0, 0.90, 2.55]`) dan resolusi tetap 480×720 — bukan kamera ortografis dengan framing terkunci seperti yang dibutuhkan atlas produksi.

**c. Pipeline gambar tidak punya preset belakang.**

```rust
// core/aetheria-engine/src/tool/generate_image.rs:37-38
"enum": ["cutout_front", "cutout_side", "backdrop", "custom"],
```

Tidak ada `cutout_back` atau `turnaround_sheet`. Jadi bahkan jalur 2D pun tidak punya sumber referensi untuk sisi belakang.

**d. `sdf_extrude` adalah relief, bukan model penuh.**

`extrude_rgba_image` membangun mesh dari silhouette dan memproyeksikan tekstur depan. Sisi samping/belakang adalah hasil ekstrusi; teksturnya tidak pernah diamati. Untuk koin, pedang, atau prop simetris, ini cukup. Untuk karakter dengan rambut, rok, dan aksesori asimetris, hasilnya akan terlihat seperti "cetakan" dari depan.

### 3.3 Kapabilitas 3D yang sudah ada

Aetheria bukan hanya pipeline 2D. Yang sudah ada:

- Renderer 3D wgpu dan pipeline rig.
- Impor VRM/GLB dan aset 3D.
- Contoh turnaround 8 sudut:

```rust
// core/aetheria-rig/examples/vrm_360_turnaround.rs:41
let yaws = [0.0f32, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];
```

- Test 8 sudut 360°:

```rust
// core/aetheria-rig/tests/m5_creative_blueprint.rs:75-79
// 8-angle 360° turnaround (0°, 45°, ..., 315°)
let rgba = scene.render_frame_rgba(&mut renderer, t, 256, 256).expect("render turnaround");
```

- Karakter prosedural dan pipeline rig/skinning.

**Kesimpulan:** mesin untuk merender 360° sudah ada. Masalahnya bukan renderer, melainkan **representasi aset** dan **jembatan dari raster ke 3D**.

### 3.4 Ringkasan gap

| Kapabilitas | Status | Bukti | Dampak |
|---|---|---|---|
| Vektorisasi raster | Ada | `raster_vectorize.rs` | Fondasi pipeline 2D |
| Cutout 2.5D depan/samping | Ada, terbatas | `CutoutViewsSpec` | Tidak bisa belakang |
| Relief SDF bertekstur | Ada | `sdf_extrude.rs` | Cocok prop, bukan karakter |
| Preview 4 sudut | Ada | `rig_studio.rs:695` | Bukan atlas produksi |
| Bake N sudut + metadata | Belum | Hanya test/example 8 sudut | Belum bisa dipakai runtime 2D |
| Jembatan image-to-3D | Belum | Tidak ada tool terkait | Raster tidak menjadi mesh |
| Rekonstruksi multi-view | Belum | Tidak ada modul | Jalur non-AI belum tersedia |
| Auto-rig mesh generatif | Belum | Rig 3D ada, auto-rig belum | Mesh hasil generasi perlu rig manual |
| Pemilih sudut + hysteresis | Belum | Tidak ada runtime atlas | Pop saat rotasi |

---

## 4. Chickxel: apa yang sebenarnya dilakukan

### 4.1 Fakta dari `FEATURES.md`

Arsip yang dibaca: `FEATURES.md` dari repositori Chickxel, baris 221–241.

| Baris | Fakta |
|---|---|
| 221 | Impor 3D `glTF 2.0 (.glb/.gltf)`, `OBJ + .mtl`, `FBX`; render CPU di dalam app. Opsi frame **"satu putaran penuh" N frame**; tiap frame `360°/N`; kamera di-fit ke gabungan semua pose sehingga ukuran/posisi tidak goyang. |
| 223 | Tool **"pixel 3D"** membuat model voxel dari kanvas depan/samping/atas dengan **naive surface nets**; batas 128×128. Ini untuk prop/pixel diorama, bukan karakter detail. |
| 236 | Preset bawaan termasuk **"8-direction turnaround 64px"** (proyeksi ortografis, sudut vertikal 30°, 8 frame), plus preset top-down 8 arah, isometrik 4 arah, side view, item icon, character animation. |
| 240–241 | FBX binary 7.x: mesh, material, tekstur, bone, skin weight, animasi. Bisa mengimpor animasi dari FBX/glTF lain dan memetakan ke bone bernama sama (termasuk Mixamo). |
| 222 | Menu **3D > 3D model open** membuka dialog impor tanpa model; drag-and-drop didukung. |
| 213, 215 | Ekspor sprite sheet, layer atlas, `.meta` Unity, dan pengelolaan hasil ekspor. |

### 4.2 Alur kerja yang direkonstruksi

```text
Model 3D (GLB/GLTF/OBJ/FBX)
  → impor + pilih tekstur/material
  → atur kamera ortografis, sudut vertikal, framing
  → pilih "one full turn" N frame
  → render N frame dengan kamera di-fit ke gabungan semua pose
  → edit pivot/skin/outline
  → ekspor sprite sheet + metadata + .meta Unity
```

Kunci yang membuat hasilnya tidak pecah:

1. **Sumbernya geometri 3D nyata**, bukan raster.
2. **Semua frame berasal dari mesh yang sama**, sehingga identitas dan proporsi konsisten.
3. **Framing dihitung dari gabungan semua pose**, bukan per frame, sehingga tidak ada goyang.
4. **Sudut diskret** (8/16/24) dengan pemilih sudut terdekat; bukan interpolasi gambar.

### 4.3 Kesimpulan

Chickxel adalah **alat produksi sprite dari model 3D**, bukan AI image-to-360. Pelajaran yang bisa diambil Aetheria bukan "tiru algoritmanya", melainkan "tiru kontrak produksinya": sumber 3D, kamera terkunci, N sudut, atlas + metadata.

---

## 5. Opsi non-AI: mesin sendiri tanpa model generatif

Bagian ini menjawab pertanyaan: *kalau benar-benar dibuat mesin sendiri tanpa model AI, memungkinkan?* Bisa, dengan batas yang jelas.

Jawaban singkat:

- **Tanpa LLM:** bisa. Model image-to-3D yang relevan bukan LLM; lihat §6.
- **Tanpa neural network:** bisa untuk prop dan karakter sederhana, asalkan ada multi-view atau template. Lihat §5.1–§5.5.
- **Satu raster otomatis, tanpa AI, untuk karakter detail:** tidak realistis. Informasi belakang tidak ada; hasilnya akan manekin, gepeng, atau penuh asumsi.

### 5.1 Visual hull / silhouette carving

**Ide:** dari beberapa siluet (depan, samping, belakang), potong ruang 3D; irisan semua kerucut pandangan menghasilkan perkiraan volume objek. Ini adalah *shape-from-silhouette* klasik, sepenuhnya geometri.

**Pipeline:**

```text
gambar multi-view
  → segmentasi latar (chroma key / flood fill / GrabCut klasik)
  → kalibrasi kamera (ortho atau proyeksi)
  → voxel grid + uji konsistensi siluet
  → marching cubes → mesh
  → proyeksi tekstur dari tiap view
  → isi lubang (simetri / PatchMatch / cat manual)
  → rig + bake N sudut
```

**Kelebihan:**

- Tidak ada neural network.
- Geometri konsisten dengan semua siluet yang diberikan.
- Bisa dijalankan offline, deterministik, kecil.

**Keterbatasan:**

- **Cekungan tidak tertangkap**: celah lengan–badan, bawah rok, sela rambut. Visual hull selalu *over-estimate* volume.
- Butuh minimal 2 view ortogonal; 4–8 view untuk hasil layak.
- Kalibrasi/alignment view harus benar; jika tidak, mesh gepeng atau berlapis.
- Tekstur belakang tetap harus diisi; tidak ada di siluet.
- Segmentasi latar pada ilustrasi ramai bisa gagal tanpa model segmentasi.

**Kualitas per aset:**

| Aset | Hasil |
|---|---|
| Prop keras, simetris | Bagus |
| Kendaraan, bangunan | Bagus–cukup |
| Karakter kartun sederhana | Cukup |
| Karakter anime detail | Kurang; perlu artis |
| Rambut/rok/aksesori tipis | Sering bolong |

### 5.2 Template humanoid fitting

**Ide:** sediakan base mesh humanoid parametrik (bukan model terlatih), lalu fit proporsi/pose ke siluet raster.

**Pipeline:**

```text
raster → siluet → deteksi landmark sederhana (rasio tubuh, posisi kepala/tangan)
  → scale/pose template
  → deform mesh ke siluet (Laplacian/ARAP)
  → proyeksi tekstur depan
  → isi belakang dengan simetri + inpainting klasik
```

**Kelebihan:** otomatis dari satu raster, tanpa model generatif.

**Keterbatasan:** hasilnya manekin; gagal untuk chibi, makhluk non-humanoid, pakaian rumit, dan pose ekstrem. Deteksi landmark tanpa ML juga rapuh.

### 5.3 Relief SDF yang sudah ada

`sdf_extrude` adalah pilihan paling murah:

- Raster → ekstrusi silhouette → tekstur depan.
- Cocok untuk koin, ikon, pedang, prop datar.
- Tidak cocok untuk karakter 360°: sisi belakang hanya hasil ekstrusi, tekstur tidak pernah diamati.

**Rekomendasi:** pertahankan untuk prop; beri label "2.5D relief", bukan "360°".

### 5.4 Atlas 8/16 arah yang digambar

**Ide:** artis (atau pipeline eksternal) menyediakan 8/16 gambar dari sudut berbeda; mesin hanya memilih frame terdekat.

**Kelebihan:**

- Setiap frame benar secara artistik.
- Tidak ada halusinasi.
- Paling mudah diprediksi untuk pixel art.

**Keterbatasan:**

- Tenaga artis besar.
- Transisi antar sudut bisa pop.
- Tidak bisa dilihat dari sudut arbitrer.
- Konsistensi antar gambar sulit tanpa referensi 3D.

Ini adalah cara game 2D klasik dan cara Chickxel mengekspor hasil 3D-nya.

### 5.5 Voxel dari tiga kanvas ortografis

Chickxel "pixel 3D" memakai depan/samping/atas + naive surface nets. Untuk Aetheria, pendekatan serupa bisa dibangun tanpa AI:

- Input: 3 kanvas (depan, samping, atas) yang disejajarkan.
- Voxel carving / surface nets.
- Output: mesh blocky berwarna.

**Cocok:** pixel art, prop, diorama.
**Tidak cocok:** karakter detail dengan rambut dan kain.

### 5.6 Inventaris algoritma klasik yang bisa dipakai

| Tahap | Algoritma non-neural | Catatan |
|---|---|---|
| Hapus latar | Chroma key, flood fill, GrabCut (GMM) | GrabCut statistikal, bukan neural |
| Segmentasi bagian | Kuantisasi warna + connected components + medial axis | Rapuh pada gradien/AA |
| Skeleton | Zhang–Suen thinning, medial axis | Butuh siluet bersih |
| Mesh | Marching cubes / surface nets | Dari voxel/SDF |
| Tekstur | Proyeksi kamera, symmetry fill, PatchMatch | PatchMatch klasik (bukan neural) |
| Skinning | Bone glow / heat diffusion | Klasik, deterministik |
| Outline | Edge detection + NPR pass | Aetheria sudah punya outline |
| Palet | OKLab quantization | Aetheria sudah punya |

### 5.7 Matriks kualitas non-AI

| Aset | Visual hull | Template | Relief SDF | Atlas 8 arah |
|---|---|---|---|---|
| Koin/prop simetris | Baik | Tidak perlu | Baik | Berlebihan |
| Kendaraan | Baik | Tidak perlu | Cukup | Baik |
| Karakter kartun simpel | Cukup | Cukup | Cukup (depan) | Baik |
| Karakter anime detail | Kurang | Kurang | Kurang | Baik (jika digambar) |
| Rambut/rok | Buruk | Buruk | Buruk | Baik (jika digambar) |

---

## 6. Opsi berbasis model non-LLM

### 6.1 Klarifikasi: LLM bukan model yang relevan

Model image-to-3D adalah **diffusion/transformer 3D**, bukan *large language model*. Larangan memakai LLM tidak menghalangi penggunaan model ini. Jika constraint-nya "tanpa LLM", jalur model generatif tetap terbuka. Jika constraint-nya "tanpa neural network sama sekali", barulah berlaku bagian 5.

### 6.2 Perbandingan model

| Model | Tahun / lisensi | Input | Output | Kekuatan | Batas | Catatan Aetheria |
|---|---|---|---|---|---|---|
| **Pixal3D** (Tencent ARC) | 2026 / MIT | 1 gambar atau multi-view | Mesh + PBR (GLB) | Pixel-aligned, resolusi 1536, ada `inference_mv.py` + `transforms.json`, low-VRAM 1024 | Dibangun di atas TRELLIS.2; berat | Kandidat terbaik 2026; multi-view cocok untuk jalur hybrid (§6.3) |
| **TRELLIS.2** (Microsoft) | 2025–2026 / MIT | 1 gambar | Mesh + PBR | 4B parameter, O-Voxel, topologi kompleks, PBR penuh | Berat; butuh GPU besar | Fondasi Pixal3D; kualitas tinggi |
| **Hunyuan3D-2.1** (Tencent) | 2025 / lisensi komunitas Tencent | 1 gambar | Mesh + PBR | Produksi PBR, demo HF, ekosistem 2.x (API server/Blender addon) | Lisensi perlu dicek untuk komersial; VRAM tinggi | Paling praktis untuk lokal/Windows |
| **CharacterGen** (SIGGRAPH'24) | 2024 / Apache-2.0 | 1 gambar | Mesh karakter anime | Pose canonicalization + multi-view + rekonstruksi; dataset VRM anime; dirancang rig-ready | Lebih tua/lambat; kualitas di bawah model 2026 | Referensi pipeline terbaik untuk karakter |
| **StdGEN** (CVPR 2025) | 2025 / cek lisensi | 1 gambar | Mesh terdekomposisi (badan, pakaian, rambut) | Dekomposisi semantik, ~3 menit, demo HF | Fokus dekomposisi, bukan turnaround | Menarik untuk rigging per bagian |
| **TripoSR** | 2024 / MIT | 1 gambar | Mesh | Sangat cepat, feed-forward | Kualitas jauh di bawah model 2025–2026 | Baseline cepat |
| **UniRig** | 2024–2025 / cek lisensi | Mesh | Skeleton + skin | Auto-rig "one model to rig them all" | Kualitas tergantung mesh | Pelengkap setelah image-to-3D |
| **Rotate Your Character** (arXiv 2601.05722) | 2026 / riset | 1 gambar | Karakter 3D | Video diffusion untuk kualitas tinggi | Ketersediaan kode belum diverifikasi | Bukti arah riset 2026 |

Catatan angka:

- Hunyuan3D-2 (bukan 2.1) melaporkan sekitar **6 GB VRAM untuk shape** dan **~16 GB untuk shape + texture** di README-nya. Angka 2.1 dan model lain bervariasi; cek README/model card masing-masing.
- Model 4B seperti TRELLIS.2 membutuhkan GPU kelas atas untuk kualitas penuh; mode low-VRAM biasanya menurunkan resolusi.
- Lisensi **kode** dan **bobot** bisa berbeda. Verifikasi keduanya sebelum distribusi.

### 6.3 Hybrid multi-view + rekonstruksi

Ini jalur kualitas tertinggi untuk karakter anime:

```text
raster depan
  → model multi-view (CharacterGen / Pixal3D MV)
  → 4–8 view konsisten (depan, 3/4, samping, belakang)
  → rekonstruksi (Pixal3D MV / TRELLIS.2 / visual hull)
  → texture back-projection
  → rig/retarget
  → bake atlas atau render real-time
```

CharacterGen melakukan pose canonicalization sebelum multi-view, sehingga pose karakter diseragamkan. Pixal3D MV menerima `transforms.json` dengan kamera eksplisit dan bisa memakai beberapa view sekaligus.

**Trade-off:** hasil paling konsisten secara gaya, tetapi pipeline paling berat dan paling banyak tahap gagal.

### 6.4 Real-time 3D vs atlas hasil bake

| Aspek | 3D real-time | Atlas hasil bake |
|---|---|---|
| Kualitas sudut | Kontinu | Diskret (8/16/24) |
| Biaya runtime | Render mesh | Sampling tekstur |
| Ukuran aset | Mesh + tekstur | Atlas PNG + JSON |
| Fleksibilitas kamera | Penuh | Terbatas |
| Cocok untuk pixel art | Perlu post-process | Langsung |
| Rigging | Perlu skeleton | Tidak perlu (frame-based) |
| Determinisme | Tergantung renderer | Tinggi |

**Aturan praktis:**

- Scene 3D/film/real-time → simpan GLB/VRM, render langsung.
- Game pixel-art/2D, atau target tanpa runtime 3D → bake atlas.
- Jangan bake atlas untuk kebutuhan kamera bebas; hasilnya akan terlihat diskret.

---

## 7. Rekomendasi arsitektur

### 7.1 Pohon keputusan

```text
Apakah aset sudah 3D (GLB/VRM/OBJ)?
├─ Ya → render real-time; tidak perlu bake.
└─ Tidak (raster)
   ├─ Target pixel-art / 2D sprite?
   │  ├─ Ya → image-to-3D (non-LLM) → bake 8/16 → atlas.
   │  └─ Tidak → image-to-3D → GLB → render real-time.
   └─ Constraint "tanpa neural network"?
      ├─ Ya → butuh multi-view/3D manual → visual hull → bake.
      └─ Tidak → model image-to-3D (Pixal3D/TRELLIS.2/Hunyuan3D).
```

### 7.2 Tiga jalur implementasi

**Jalur A — Image-to-3D + bake (rekomendasi utama untuk otomasi).**

```text
raster PNG
  → segmentasi latar
  → image-to-3D (lokal/API)
  → GLB bertekstur
  → auto-rig / retarget
  → bake N sudut (ortografis, framing terkunci, pivot kaki)
  → atlas + metadata
  → runtime pilih sudut terdekat
```

Kelebihan: otomatis, 360° konsisten secara geometri.
Kekurangan: halusinasi belakang, VRAM, lisensi, kualitas rig.

**Jalur B — Multi-view non-AI + visual hull.**

```text
raster + view tambahan (artis/eksternal)
  → segmentasi + kalibrasi
  → visual hull → marching cubes
  → proyeksi tekstur + inpainting klasik
  → bake N sudut
```

Kelebihan: tanpa model generatif, deterministik, offline.
Kekurangan: butuh multi-view; cekungan hilang; kualitas terbatas.

**Jalur C — 2.5D puppet (fallback, bukan 360°).**

```text
raster
  → vectorize/cutout
  → front/side/back layers
  → pilih view terdekat
```

Kelebihan: murah, cepat, sudah hampir ada.
Kekurangan: diskret, pop, tidak bisa sudut arbitrer. **Jangan klaim 360°.**

### 7.3 Tingkatan produk dan janji yang jujur

| Tier | Input | Teknologi | Yang boleh diklaim |
|---|---|---|---|
| 0 | GLB/VRM/OBJ | Renderer 3D | "360° penuh, real-time" |
| 1 | Raster | Image-to-3D + bake | "360° dari model 3D; kualitas tergantung model" |
| 2 | Raster + multi-view | Visual hull + bake | "360° non-AI; butuh beberapa view" |
| 3 | Raster | Cutout 2.5D | "2.5D / 8 arah" — **bukan** 360° |

### 7.4 Default yang disarankan untuk Aetheria

1. **Pertahankan jalur 3D sebagai jalur utama** untuk karakter dan film.
2. **Tambahkan jalur image-to-3D** sebagai jembatan raster → 3D; pilih Pixal3D atau Hunyuan3D-2.1 untuk spike pertama.
3. **Generalisasi bake turnaround** dari 4 sudut tetap menjadi N sudut + ortografis + metadata; ini pekerjaan paling kecil dengan dampak besar.
4. **Pertahankan `sdf_extrude` untuk prop**, dengan label 2.5D.
5. **Tambahkan `back`/`three_quarter` ke cutout hanya sebagai stopgap**, bukan solusi 360°.

---

## 8. Desain teknis bake N sudut

### 8.1 Kamera dan framing

| Parameter | Nilai yang disarankan | Alasan |
|---|---|---|
| Proyeksi | Ortografis | Tidak ada distorsi perspektif antar sudut |
| Framing | Bounding box gabungan semua pose | Mencegah goyang |
| Pivot | Kaki/titik tanah | Konsisten untuk game |
| Margin | 5–10% | Ruang outline |
| Resolusi | 128/256/512 px per frame | Tergantung target |
| Sudut vertikal | 0–30° | Turnaround standar |
| Lighting | Netral, arah tetap | Konsisten antar frame |

### 8.2 Jumlah sudut

| Jumlah | Kegunaan | Catatan |
|---:|---|---|
| 4 | Preview/prop | Pop terlihat |
| 8 | Pixel-art standar | Kompromi terbaik |
| 16 | HD/2D halus | Pop minimal |
| 24–32 | Film/rotasi halus | Atlas besar |

Untuk pixel art, 8 arah adalah standar industri. Untuk karakter HD 2D, 16 arah sudah jauh lebih baik.

### 8.3 Atlas dan metadata

Contoh metadata:

```json
{
  "version": 1,
  "source": "glb",
  "frameWidth": 256,
  "frameHeight": 256,
  "count": 8,
  "yawOffsetDeg": 0,
  "pivot": [128, 236],
  "metersPerPixel": 0.004,
  "fps": 12,
  "anglesDeg": [0, 45, 90, 135, 180, 225, 270, 315],
  "atlas": "character_turnaround.png"
}
```

Aturan:

- `count` dan `anglesDeg` harus konsisten.
- `pivot` dalam koordinat piksel frame.
- `yawOffsetDeg` menentukan arah 0° (menghadap kamera atau menghadap sumbu dunia).
- Simpan juga `sourceHash`/provenance untuk audit.

### 8.4 Pemilihan sudut runtime

```text
index = round(((yaw - yawOffset) mod 360) / (360 / count)) mod count
```

Tambahkan hysteresis di batas:

```text
jika |yaw - batas| < h:
    pertahankan index lama
selain itu:
    index = ...
```

Untuk pixel art: **jangan crossfade**; gunakan nearest. Untuk HD: crossfade 1–2 frame opsional, tetapi harus diuji agar tidak terlihat ghosting.

### 8.5 Post-process pixel art

1. Render RGBA.
2. Quantize palet (OKLab; Aetheria sudah punya).
3. Hapus anti-aliasing / alpha blending yang tidak diinginkan.
4. Outline NPR konsisten.
5. Ekspor atlas + metadata.

### 8.6 QA

Usulan metrik (ambang harus dikalibrasi pada aset nyata):

| Metrik | Usulan ambang | Cara ukur |
|---|---|---|
| Pivot drift | ≤ 1 px | Centroid kaki antar frame |
| Bounding-box height variation | ≤ 2% | Tinggi siluet |
| Missing frame | 0 | Alpha non-kosong |
| Silhouette IoU antar sudut berdekatan | ≥ 0.75 | Masker alpha |
| Texture seam | Tidak ada garis tajam | Review visual |
| Orbit review | Tidak ada lompatan | Render GIF 36 sudut |

---

## 9. Gap implementasi dan rencana kerja

> Semua perubahan di bawah adalah **usulan**, belum dikerjakan. Estimasi bersifat awal dan bukan komitmen.

### 9.1 Perubahan yang diusulkan

| Area | Perubahan | Alasan |
|---|---|---|
| `rig_studio.rs` | Parameter `turnaroundFrames`, `angleOffset`, `ortho`, `pivot`; output metadata | Generalisasi dari 4 sudut tetap |
| Modul baru `turnaround_bake` | Atlas exporter + metadata JSON | Dibutuhkan runtime 2D |
| `cutout_rig.rs` | `back` + `three_quarter` opsional | Stopgap 2.5D |
| Tool baru `image_to_3d` | Panggil sidecar lokal/API; output GLB + provenance | Jembatan raster → 3D |
| `generate_image.rs` | Preset multi-view (front/side/back) | Jalur B non-AI |
| Runtime | Loader atlas + pemilih sudut + hysteresis | Konsumsi hasil bake |

### 9.2 Fase kerja

**F0 — Spike dan benchmark (1–2 hari).**

- Ambil 10 raster: prop, karakter simpel, karakter anime.
- Jalankan 2 model (mis. Pixal3D low-VRAM, Hunyuan3D-2.1).
- Render 8 sudut; nilai siluet, tekstur belakang, dan rig.
- Output: tabel keputusan model + batas kualitas.

**F1 — Bake N sudut + atlas (3–5 hari).**

- Generalisasi `renderTurnaround`.
- Kamera ortografis + framing gabungan.
- Atlas + metadata + test unit.
- Acceptance: 8/16 frame, pivot stabil, tidak ada frame hilang.

**F2 — Jembatan image-to-3D (5–10 hari).**

- Tool `image_to_3d` + sidecar/API.
- Error handling, timeout, provenance, isolasi workspace.
- Acceptance: raster → GLB → bake end-to-end.

**F3 — Multi-view/rekonstruksi (5–10 hari, opsional).**

- Multi-view conditioning atau visual hull.
- Texture projection + inpainting.
- Acceptance: 4 view → mesh tanpa lubang besar.

**F4 — Rig/retarget + QA (3–5 hari, opsional).**

- Auto-rig/retarget ke skeleton Aetheria.
- QA rotasi + visual regression.

### 9.3 Rencana test

| Level | Test |
|---|---|
| Unit | Mapping sudut, parsing metadata, slicing atlas |
| Integrasi | Bake 8/16, render orbit, cek pivot |
| E2E | Raster → 3D → bake → rotasi di scene |
| Visual | Orbit GIF + perbandingan siluet |
| Regresi | Snapshot atlas untuk aset uji |

---

## 10. Risiko, biaya, dan lisensi

### 10.1 Risiko teknis

| Risiko | Dampak | Mitigasi |
|---|---|---|
| Halusinasi belakang | Tekstur/geometri salah | Multi-view, review manusia, batasi klaim |
| Geometri tipis (rambut, jari) | Bolong/putus | Model lebih baik, cleanup, artist pass |
| Rigging mesh generatif | Animasi rusak | UniRig/manual, uji deformasi |
| Texture seam | Garis terlihat | Back-projection + inpainting |
| VRAM/latensi | Tidak bisa lokal | Low-VRAM, API, antrean |
| Model drift | Hasil berubah antar versi | Pin versi + hash output |
| Segmentasi latar gagal | Siluet kotor | Background polos, manual mask |
| Atlas popping | Terlihat melompat | 16+ sudut, hysteresis |

### 10.2 Biaya

- **Lokal:** GPU 16 GB+ untuk kualitas penuh; waktu puluhan detik–menit per aset; tidak ada biaya API.
- **API:** biaya per gambar; latensi jaringan; perlu kebijakan privasi.
- **Non-AI:** biaya artis untuk multi-view; komputasi kecil.
- **Penyimpanan:** atlas 8×256² ≈ 0,5 MP; 16×512² ≈ 4 MP; masih wajar.

### 10.3 Lisensi

| Komponen | Lisensi | Catatan |
|---|---|---|
| Pixal3D | MIT | Cek lisensi bobot |
| TRELLIS.2 | MIT | Cek lisensi bobot |
| TripoSR | MIT | Baseline |
| CharacterGen | Apache-2.0 | Cek dependensi |
| Hunyuan3D-2.x | Lisensi komunitas Tencent | Perlu review komersial |
| StdGEN / UniRig / Rotate Your Character | Belum diverifikasi | Cek sebelum dipakai |
| VRM sampel | VRM Public License 1.0 | Lihat `docs/legal/LISENSI-MODEL-KARAKTER.md` |

Prinsip yang sudah dipakai repo: jangan distribusikan mesh VRM hasil deformasi; output aplikasi berupa gambar/video. Untuk model image-to-3D, lisensi **bobot** dan **output** harus dicek terpisah dari lisensi kode.

---

## 11. Keputusan yang masih terbuka

1. **Target produk:** karakter 3D real-time, sprite atlas 2D, atau keduanya?
2. **Constraint:** "tanpa LLM" atau "tanpa neural network sama sekali"?
3. **Hardware baseline:** VRAM minimum yang didukung? Perlu offline penuh?
4. **Kualitas minimum:** prop, karakter simpel, atau karakter anime detail?
5. **Lisensi:** boleh memakai model komunitas Tencent? Boleh mengirim gambar ke API?
6. **Jalur non-AI:** siapa yang menyediakan multi-view — artis, pengguna, atau model eksternal?

Jawaban atas pertanyaan-pertanyaan ini menentukan apakah prioritasnya Jalur A, B, atau C.

---

## 12. Referensi

### 12.1 Source code Aetheria (working tree 2026-12-03)

> Catatan: `renderTurnaround`, `extrude_rgba_image`, dan `mesh_to_textured_glb` **tidak ditemukan di `HEAD c218b8e`**; ketiganya berasal dari perubahan working tree yang belum di-commit. Verifikasi ulang terhadap `HEAD`/commit target sebelum memakai rujukan ini sebagai bukti fitur tersedia.

- `core/aetheria-rig/src/cutout_rig.rs:53-57` — `CutoutViewsSpec { front, side }`.
- `core/aetheria-rig/src/cutout_rig.rs:527-531` — view swap pada `cos_facing.abs() < 0.57` (~55°).
- `core/aetheria-engine/src/tool/rig_studio.rs:70` — `renderTurnaround` 4 sudut.
- `core/aetheria-engine/src/tool/rig_studio.rs:695` — `angles = [0, 90, 180, 270]`.
- `core/aetheria-engine/src/tool/rig_studio.rs:705-718` — preview 480×720, kamera perspektif `fov 38`.
- `core/aetheria-engine/src/tool/generate_image.rs:37-38` — preset `cutout_front`, `cutout_side`, `backdrop`, `custom`.
- `core/aetheria-rig/src/sdf_extrude.rs:322` — `extrude_rgba_image`.
- `core/aetheria-rig/src/sdf_extrude.rs:546` — `mesh_to_textured_glb`.
- `core/aetheria-rig/examples/vrm_360_turnaround.rs:41` — 8 yaw 0–315°.
- `core/aetheria-rig/tests/m5_creative_blueprint.rs:75-79` — test 8 sudut.
- `docs/legal/LISENSI-MODEL-KARAKTER.md` — lisensi VRM sampel.

### 12.2 Chickxel

- Repositori: `https://github.com/1000Pro-1997/Chickxel`
- `FEATURES.md` baris 221–241 (impor 3D, turnaround, pixel 3D, preset 8 arah, FBX/animation).

### 12.3 Model dan proyek eksternal

- Pixal3D: `https://github.com/TencentARC/Pixal3D` (SIGGRAPH 2026, MIT, multi-view inference).
- TRELLIS.2: `https://github.com/microsoft/TRELLIS.2` (4B, MIT, O-Voxel, PBR).
- Hunyuan3D-2.1: `https://github.com/Tencent-Hunyuan/Hunyuan3D-2.1`.
- CharacterGen: `https://github.com/zjp-shadow/CharacterGen` (SIGGRAPH'24, Apache-2.0).
- StdGEN: `https://github.com/hyz317/StdGEN` (CVPR 2025).
- UniRig: `https://github.com/VAST-AI-Research/UniRig`.
- TripoSR: `https://github.com/VAST-AI-Research/TripoSR`.
- Rotate Your Character: `https://arxiv.org/abs/2601.05722`.

---

## 13. Lampiran

### 13.1 Glosarium

| Istilah | Arti |
|---|---|
| **Bas-relief ambiguity** | Banyak bentuk 3D berbeda menghasilkan citra 2D yang sama dari satu sudut. |
| **Visual hull** | Perkiraan volume dari irisan siluet multi-view. |
| **Marching cubes** | Algoritma ekstraksi mesh dari field volumetrik. |
| **Surface nets** | Alternatif marching cubes yang lebih sederhana; dipakai Chickxel pixel 3D. |
| **SDF** | Signed distance field; representasi permukaan secara implisit. |
| **UV / texture projection** | Pemetaan tekstur 2D ke permukaan 3D. |
| **Retargeting** | Memindahkan animasi/rig antar skeleton. |
| **Atlas** | Kumpulan frame dalam satu gambar + metadata. |
| **Hysteresis** | Menahan pilihan saat nilai mendekati batas, mencegah flicker. |
| **PBR** | Physically based rendering; material dengan albedo/roughness/metalness. |

### 13.2 Log bukti

- `git rev-parse --short HEAD` → `c218b8e`; branch `main`; commit 2026-12-03.
- Pembacaan source: `cutout_rig.rs`, `rig_studio.rs`, `generate_image.rs`, `sdf_extrude.rs`, `vrm_360_turnaround.rs`, `m5_creative_blueprint.rs`.
- Pembacaan dokumen: `FEATURES.md` Chickxel; README CharacterGen, Pixal3D, TRELLIS.2, Hunyuan3D-2.1, StdGEN, UniRig; arXiv 2601.05722.
- Tidak dijalankan: inferensi model, benchmark VRAM, uji visual atlas.

### 13.3 Contoh selector runtime

```ts
type TurnaroundMeta = {
  count: number;
  yawOffsetDeg: number;
  anglesDeg: number[];
};

export function pickTurnaroundFrame(
  yawDeg: number,
  meta: TurnaroundMeta,
  prevIndex: number | null,
  hysteresisDeg = 3,
): number {
  const step = 360 / meta.count;
  const rel = ((yawDeg - meta.yawOffsetDeg) % 360 + 360) % 360;
  const raw = Math.round(rel / step) % meta.count;

  if (prevIndex === null) return raw;

  const prevCenter = prevIndex * step;
  let delta = Math.abs(rel - prevCenter);
  delta = Math.min(delta, 360 - delta);

  // Tetap di frame lama selama masih dekat pusat frame tersebut.
  if (delta < step / 2 - hysteresisDeg) return prevIndex;
  return raw;
}
```

### 13.4 Matriks klaim yang jujur

| Jalur | Boleh diklaim 360°? | Boleh diklaim otomatis dari 1 raster? | Boleh diklaim tanpa AI? |
|---|---:|---:|---:|
| 3D manual/scan | Ya | Tidak | Ya |
| Image-to-3D + bake | Ya (dengan catatan kualitas) | Ya | Tidak |
| Multi-view + visual hull | Ya | Tidak (butuh multi-view) | Ya |
| Relief SDF | Tidak | Ya | Ya |
| Cutout 2.5D | Tidak | Ya | Ya |
| Atlas 8 arah | Terbatas (8 arah) | Tidak | Ya |

---

**Kesimpulan akhir:** 360° yang benar bukan masalah renderer, melainkan masalah **informasi**. Aetheria sudah bisa merender 360° untuk aset 3D; untuk raster, satu-satunya jalan yang dapat dipertanggungjawabkan adalah menambah informasi (image-to-3D, multi-view, atau 3D manual) sebelum rotasi. Semua jalur lain harus diberi label 2.5D/8 arah, bukan 360°.
