# Aetheria Blender-Lite: Arah Pengerjaan Mesin Sculpt, Paint & NPR Native untuk LLM

Dokumen ini merumuskan arah arsitektur dan tahapan pengerjaan agar **LLM di dalam Aetheria** dapat langsung merancang, memahat (*sculpt*), melukis tekstur (*paint*), dan menyempurnakan karakter/aset 3D bergaya ilustrasi *painterly* (anime / Ghibli / concept art) **secara native di `core/aetheria-rig/`** — tanpa bergantung pada instalasi Blender maupun jembatan MCP eksternal.

---

## 0. Tujuan Inti (Keputusan Owner, 2026-11-30)

> **Karakter bergaya anime yang bisa diputar 360°.** Dilihat dari depan, samping, 3/4, maupun belakang, hasilnya tetap terlihat seperti ilustrasi anime — tidak aneh, tidak seperti boneka kaku, dan tidak "rusak" di sudut tertentu.

Semua keputusan teknis di dokumen ini diukur terhadap tujuan ini. Fitur yang bagus di satu sudut tapi aneh di sudut lain dianggap **belum lulus**.

### 0.1 Kenapa Ini Sulit (dan Kenapa Prototipe Sekarang Belum Cukup)
* **Gambar anime 2D itu "curang" per sudut.** Ilustrator menggambar ulang wajah, hidung, dan rambut untuk tiap sudut pandang. Model 3D tidak bisa menggambar ulang — satu bentuk harus terlihat benar dari semua arah.
* **Prototipe `overalls_girl_3d.rs` (Tahap 1) sudah mencapai batasnya.** Badan disusun dari potongan kaku per tulang (`lathe`/`box`/`sweep`), sehingga sambungan bahu, pinggang, dan lutut terlihat seperti action figure. Shader painterly dan `subsurf` tidak bisa menutupi masalah struktur ini.
* **Kesimpulan:** fondasi mesh harus diganti menjadi **satu mesh utuh yang di-skin** ke 22 tulang (lihat §0.3), bukan potongan per tulang.

### 0.2 Teknik Wajib agar Anime Terlihat Benar dari 360°
Teknik-teknik berikut lazim dipakai pada game/film anime 3D. Semuanya masuk daftar kerja:

| # | Teknik | Masalah yang Diatasi |
|---|---|---|
| 1 | **Satu mesh utuh ber-skin** (bukan potongan kaku) | Sambungan bahu/siku/pinggang/lutut tidak terlihat patah saat berputar atau bergerak |
| 2 | **Normal wajah yang dihaluskan / ditransfer dari bentuk bulat** | Bayangan wajah tidak belang di hidung dan pipi; wajah tetap bersih seperti gambar anime |
| 3 | **Bayangan wajah berbasis peta arah cahaya (SDF face shadow)** | Batas bayangan di wajah membentuk kurva rapi khas anime, bukan mengikuti tiap lekuk geometri |
| 4 | **Mata, alis, mulut sebagai tekstur di wajah + rongga mata sedikit cekung** | Mata tetap terbaca dari 3/4 dan menyempit wajar dari samping |
| 5 | **Hidung hanya sebagai garis/titik ujung**, bukan geometri yang menimbulkan bayangan | Wajah depan tetap bersih; profil samping tetap punya hidung |
| 6 | **Rambut berlapis per gumpalan** dengan volume belakang kepala | Siluet kepala terbaca dari depan, samping, dan belakang |
| 7 | **Ketebalan outline dikontrol per-vertex** | Garis tinta tipis di wajah, tebal di siluet luar; tidak menebal aneh di sudut tertentu |
| 8 | **Koreksi bentuk tergantung sudut kamera** (*view-dependent blendshape*) | Dagu/rahang/posisi mata digeser sedikit sesuai sudut agar mirip cara ilustrator menggambar |

### 0.3 Fondasi Mesh: Keputusan yang Masih Terbuka
Dua jalur di bawah sama-sama menghasilkan satu mesh utuh ber-skin. Owner belum memilih; keduanya bisa digabung.

* **Jalur A — Base Mesh Anime Profesional (`.glb`/VRM berlisensi CC0, gaya VRoid):**
  100% lokal, instan, gratis. LLM mengatur morph (proporsi, wajah), melukis tekstur, dan memasang rambut/aksesori. `gltf_model.rs` + `gltf_actor.rs` sudah bisa memuat mesh ber-skin.
  *Risiko:* perlu mencari/menyiapkan base mesh berlisensi kompatibel GPL-3.0-or-later; variasi bentuk dibatasi oleh base mesh.
* **Jalur B — Image-to-3D (Hunyuan3D / TRELLIS lokal, atau API Tripo3D / Meshy / Rodin):**
  Menyalin detail rumit langsung dari gambar input (lipatan kain, sepatu, tas).
  *Risiko:* butuh GPU besar (lokal) atau biaya API (bertentangan dengan prioritas "render lokal tanpa biaya cloud"); hasil perlu auto-rig dan pembersihan; tampilan belakang ditebak model.

### 0.4 Mesin Silhouette Guide + Auto-Fit Proporsi
User mengirim gambar karakter dengan latar polos → mesin membuat **siluet hitam-putih** yang dipakai LLM sebagai patokan.

* **Alur:**
  1. Pisahkan latar polos → mask hitam-putih (pakai ulang `detect_corner_key_rgb` + `soft_matte_key_frame` dari `sprite_clip.rs`).
  2. Ukur dari mask: tinggi kepala vs tinggi badan, lebar bahu, posisi pinggang, lutut, pergelangan kaki, lebar celana, ukuran sepatu.
  3. **Auto-fit** `RigProportions` dan morph base mesh dari ukuran tersebut — dihitung matematis, bukan ditebak LLM.
  4. Render 3D sudut depan → timpa dengan siluet patokan → **overlay selisih** (merah = kurang, biru = berlebih) + skor IoU (fungsi IoU sudah ada di `part_spike.rs`).
  5. LLM melihat overlay dan menyesuaikan bagian yang meleset (maks. 2–3 putaran).
* **Manfaat:** proporsi dan pose jadi akurat; iterasi LLM jauh lebih cepat karena ada patokan visual yang jelas.
* **Batas jujur:** siluet hanya memberi bentuk luar. Detail dalam (mata, lipatan kain, tali sepatu, sapuan kuas) tetap ditentukan oleh base mesh dan tekstur. Siluet satu sudut (depan) tidak menjamin samping/belakang benar — itu tugas §0.2.

### 0.5 Kriteria Lulus "Anime 360°"
1. **Turnaround 8 sudut** (`0°, 45°, 90°, 135°, 180°, 225°, 270°, 315°`) dirender dalam satu lembar dan diserahkan ke owner untuk penilaian buta. Agen tidak menilai sendiri "bagus/mirip".
2. **Siluet depan vs gambar patokan:** IoU dilaporkan sebagai angka (ambang lulus ditetapkan owner setelah baseline pertama).
3. **Bebas artefak terukur:** nol NaN, nol segitiga terbalik (cek winding), outline tidak melebihi batas lebar di semua 8 sudut.
4. **Tahan gerak:** turnaround diulang pada pose `idle` dan 120 frame `walk` (G4) tanpa sambungan terbuka.

---

## 1. Masalah & Visi Inti

Dari hasil spike Prompt 19 (`decal_paint.rs`, `part_spec.rs`, `part_mesh.rs`, `part_attach.rs`) dan uji coba karakter `overalls_girl_3d.rs`:

* **Yang sudah terbukti berhasil:**
  * Pipeline Rust murni (`tiny-skia` 2D + mesh prosedural 3D + `wgpu` `RigRenderer`) sangat cepat (`~20 ms` raster decal 512×512, `~2.5–3.1 ms/frame` render GPU), 100% deterministik lintas-proses (G1), aman terhadap JSON tak tepercaya (G2), dan menempel presisi pada 22 tulang `WorldSkeleton` selama 120 frame animasi (G4).
* **Kesenjangan kualitas yang teridentifikasi:**
  1. Primitif dasar (`box`, `sphere`, `lathe`, `sweep`) masih menghasilkan siluet kaku/geometris bila dipakai memahat kepala anime atau pakaian longgar.
  2. UV bola (`uv_sphere`) melar 2:1 di area wajah sehingga melukis mata anime rentan distorsi.
  3. Shader `toon.wgsl` & `outline.wgsl` saat ini berupa cel-shading 2-band rata + outline ketebalan seragam — belum punya nuansa *painterly brushwork*, *paper grain*, dan garis tinta tebal-tipis organik.
  4. `decal_paint.rs` baru punya primitif vektor keras (`rect`, `ellipse`, `poly`, `path`), belum punya kuas ilustratif (`brush_stroke`, `wash`, `hatch`, `stitch`).

**Visi:** Mengambil **5 konsep paling berdampak dari Blender** (Base Mesh + Shape Keys, Modifier Stack, Painterly NPR Shader + Sketchy Line Art, Texture Paint Brush, dan Visual Feedback Loop), lalu menyederhanakannya menjadi **kontrak JSON deklaratif yang mudah ditulis LLM** di dalam `aetheria-rig`.

```mermaid
flowchart LR
    LLM["Agent LLM (Aetheria Harness)"] -->|"JSON Deklaratif (Base + Morph + Modifiers + Paint)"| Val["Validator G2/G3 ([PERIKSA])"]
    Val --> Geom["Base Mesh + Shape Keys + Modifier Stack (Rust CPU)"]
    Val --> Tex["Painterly 2D Canvas (tiny-skia + Brush Ops)"]
    Geom --> Rig["22-Bone WorldSkeleton (G4 Rig-Follow)"]
    Tex --> GPU["RigRenderer (wgpu: Painterly Toon + Sketchy Ink)"]
    Rig --> GPU
    GPU -->|"4-Angle Preview (< 50 ms)"| LLM
```

---

## 2. Fondasi yang Sudah Tersedia di Repo

| Komponen | Lokasi di Repo | Status |
|---|---|---|
| Kanvas 2D `tiny-skia` + validator G2/G3 | `core/aetheria-rig/src/decal_paint.rs` | Siap pakai, akan diperkaya op kuas |
| Skema & validator 3D + relasional + `mirrorBone` | `core/aetheria-rig/src/part_spec.rs` | Siap pakai, akan ditambah `modifiers` & `morphs` |
| Generator 5 primitif CCW + welded smooth normals | `core/aetheria-rig/src/part_mesh.rs` | Siap pakai, akan ditambah `subsurf` & modifier |
| Lampiran tulang + cache GPU + uji G4 120-frame | `core/aetheria-rig/src/part_attach.rs` | Siap pakai |
| Hook tipis `RigScene` (Opsi A, invariansi G7) | `core/aetheria-rig/src/scene.rs` | Siap pakai |
| Shader cel-shading & inverted-hull outline | `core/aetheria-rig/src/shaders/toon.wgsl`, `outline.wgsl` | Siap di-upgrade ke NPR painterly |
| Impor `.glb` / `.vrm` + MToon + VRM spring bones | `core/aetheria-rig/src/gltf_model.rs`, `gltf_actor.rs` | Tetap dipertahankan sebagai jalur pelengkap |
| Harness CLI offline (`spike`, `validate-render`) | `core/aetheria-rig/examples/part_spike.rs` | Siap dipakai untuk regresi & loop LLM |

---

## 3. Arsitektur 5 Pilar "Blender-Lite"

### Pilar 1 — Base Mesh Library + Shape Keys (Morph Targets)
LLM tidak lagi membangun anatomi manusia dari bola/silinder, melainkan memilih **base mesh** bertopologi bersih + mengatur slider **morph**:
* **Base Kepala Anime (`anime_head_v1`):**
  * Topologi organik (dahi, pipi, rahang, dagu lembut, hidung halus, telinga) dengan **UV wajah planar/front-projected** (rasio 1:1 tanpa distorsi bola!).
  * Morph keys: `cheekFullness`, `chinSharpness`, `jawWidth`, `faceLength`, `headScale`.
* **Base Tubuh Proporsional (`body_youth`, `body_hero`, `body_chibi`):**
  * Sendi siku/lutut mulus tanpa celah, bahu & pinggul natural, tangan berjari sederhana/bersarung.
  * Morph keys: `headRatio` (mis. 4.8 untuk gaya Ghibli youth, 6.5 untuk anime hero), `shoulderWidth`, `limbSlimness`.

### Pilar 2 — Modifier Stack Deklaratif (Pengganti Blender Modifiers)
Setiap bagian (`PartSpec`) dapat menyertakan array opsional `modifiers` yang dieksekusi deterministik di CPU sebelum upload GPU:
1. **`subsurf`** *(Catmull-Clark Subdivision, level `1..=2`)*: mengubah kotak/silinder kasar (mis. overall longgar, sepatu bot, topi, tas) menjadi bentuk organik melengkung halus seperti hasil sculpt.
2. **`solidify`** *(thickness `0.002..=0.05` m)*: memberi ketebalan kain pada kerah, bandana, lengan baju, manset lipat, dan jubah.
3. **`shrinkwrap`** *(target body/bone, offset `0.005..=0.04` m)*: membungkus kain/baju/overall/sabuk agar menempel rapi di atas badan tanpa tembus (*clipping*).
4. **`cloth_folds`** *(amplitude, frequency, direction)*: menambahkan lipatan kain organik pada celana overall, lengan tee, dan syal tanpa perlu memahat manual.
5. **`curve_ribbon`** *(Bezier + width/thickness taper + tilt)*: khusus rambut berlapis, poni menyapu, kepang, tali selempang, dan daun/tangkai.
6. **`mirror`** *(sudah ada via `mirrorBone`, auto-CCW)*: simetri kiri/kanan tanpa skala negatif.

Contoh singkat yang ramah LLM:
```json
{
  "id": "overall_leg_l",
  "bone": "ThighL",
  "prim": "lathe",
  "profile": [[0.03, 0.10], [-0.15, 0.11], [-0.34, 0.09]],
  "modifiers": [
    { "op": "cloth_folds", "amp": 0.045, "freq": 5 },
    { "op": "subsurf", "level": 1 }
  ],
  "mirrorBone": "ThighR",
  "decal": { "paint": "overalls_denim.json" }
}
```

### Pilar 3 — Painterly NPR Shader & Variable-Width Sketchy Ink
Upgrade terukur pada `toon.wgsl` dan `outline.wgsl` (dikontrol lewat parameter gaya agar preset lama tidak rusak / **G7 tetap lulus**):
* **Painterly Shadow Ramp (`toon.wgsl`):**
  * Mendukung mode opsional `painterly_strength` (default `0.0` untuk kompatibilitas mundur): mendistorsi batas terang–gelap dengan fungsi noise kuas deterministik (*procedural brush FBM*) + 3-band ramp (*lit -> warm midtone -> cool shadow*).
  * Efek tipis *paper grain* di ruang layar / objek agar terasa seperti lukisan gouache/cat air di atas kertas.
* **Organic Variable-Width Ink Outline (`outline.wgsl`):**
  * Ketebalan garis tinta bervariasi berdasarkan sudut terhadap cahaya (*tebal di sisi bayangan & lekukan, tipis di sisi terkena cahaya*) + sedikit *organic pen-pressure wobble* deterministik (meniru *Grease Pencil Line Art*).

### Pilar 4 — Painterly 2D Texture Canvas (`decal_paint.rs` v2)
Memperluas `PaintOp` di `decal_paint.rs` dengan primitif ilustratif (semua tetap pure-CPU `tiny-skia`, deterministik G1, dan dibatasi anggaran G2/G3):
* `brush_stroke`: kurva dengan lebar bervariasi (*taper start/end*) dan tepi kuas lembut/bertekstur.
* `wash`: sapuan cat air radial/linear transparan berlapis (untuk pipi merona, gradasi kain, bayangan lipatan).
* `hatch`: arsiran garis tinta paralel/silang untuk lipatan denim/celana/topi.
* `stitch`: garis jahitan putus-putus mengikuti path (saku, overall, tas kulit).
* **Face Painter Preset Helper:** template parametrik di atas UV wajah planar (`eyeStyle`, `irisColor`, `lashWeight`, `blushStrength`, `browAngle`, `mouthShape`) sehingga LLM dapat menggambar ekspresi wajah anime rapi tanpa menghitung koordinat piksel mentah.

### Pilar 5 — Native Visual Design Loop di Agent Harness
Menggantikan pola Blender MCP (`execute_blender_code` + `get_viewport_screenshot`) dengan tool internal Aetheria yang 10× lebih cepat dan 100% lokal:
* Tool internal `rig_design_preview` di `core/aetheria-engine/`:
  1. Menerima `CharacterDesignSpec` (base + morphs + parts/modifiers + paints) dalam folder proyek terisolasi (`resolve_isolated_path`).
  2. Menjalankan validasi G2/G3 (`[PERIKSA]`) dan uji rig-follow G4 (sampling pose `idle` + `walk`).
  3. Merender lembar 4 sudut (`0°, 45°, 90°, 180°`) + close-up wajah dalam `< 50 ms` pada GPU lokal.
  4. Mengembalikan gambar preview + metrik ringkas ke LLM untuk iterasi visual otomatis (maks. 2–3 putaran).

---

## 4. Tahapan Pengerjaan (`Langkah -> Verifikasi`)

> [!IMPORTANT]
> **Revisi 2026-11-30 (setelah Tahap 1):** Tahap 1 sudah selesai (`mesh_modifiers.rs`, `anime_base.rs`, shader painterly opt-in; 46/46 tes lulus, G7 tetap identik). Namun prototipe potongan-kaku terbukti tidak bisa mencapai tujuan §0. Urutan berikutnya diubah menjadi:
> 1. **Tahap 1B — Fondasi mesh ber-skin:** owner memilih Jalur A / B / gabungan (§0.3), lalu satu karakter uji dimuat sebagai mesh utuh ber-skin.
> 2. **Tahap 1C — Teknik anime 360°:** terapkan §0.2 butir 2, 3, 4, 5, 7 lebih dulu (dampak terbesar di wajah), lalu butir 8.
> 3. **Tahap 1D — Silhouette Guide + Auto-Fit (§0.4).**
> 4. Baru lanjut Tahap 2–4 di bawah (kuas painterly, modifier kain/rambut, tool loop agen).
>
> Setiap tahap ditutup dengan lembar turnaround 8 sudut (§0.5).

### Tahap 1 — Fondasi Visual & Anatomi (Lompatan Kualitas Terbesar)
* **Modul baru/ubah:**
  * `core/aetheria-rig/src/mesh_modifiers.rs`: implementasi `catmull_clark_subsurf`, `solidify`, `cloth_folds` (dengan batas vertex G3 `<= 4.000/part`, `<= 20.000/karakter`).
  * `core/aetheria-rig/src/anime_base.rs`: base mesh `anime_head_v1` (UV wajah planar 1:1) + shape keys dasar + sendi lengan/kaki mulus.
  * Upgrade opsional `toon.wgsl` & `outline.wgsl` (`painterly_strength = 0.0` default agar G7 baseline lama 100% identik).
* **Verifikasi & E2E:**
  * `cargo test -p aetheria-rig` lulus (termasuk validasi WGSL via `naga`, uji G1 determinisme subsurf, uji G7 invariansi baseline).
  * E2E: render karakter uji 4 sudut dengan `painterly_strength = 0.0` vs `0.7` dan simpan lembar A/B untuk verifikasi visual owner.

### Tahap 2 — Kanvas Kuas Painterly & Modifier Kain/Rambut
* **Modul baru/ubah:**
  * Perluas `core/aetheria-rig/src/decal_paint.rs` dengan `brush_stroke`, `wash`, `hatch`, `stitch`, dan `face_preset`.
  * Tambah `shrinkwrap` & `curve_ribbon` (dengan tilt/taper untuk rambut & tali) di `mesh_modifiers.rs` dan hubungkan ke `part_spec.rs` / `part_mesh.rs`.
* **Verifikasi & E2E:**
  * Unit test G1 (determinisme lintas panggilan), G2 (≥ 6 kasus input rusak untuk op baru), G3 (raster `<= 500 ms` debug).
  * E2E: bangun ulang karakter uji (topi terbalik, kepang, bandana polkadot, overall longgar, tas selempang, sepatu bot kuning) murni lewat JSON deklaratif, jalankan 2× proses terpisah (G1), dan verifikasi 120 frame `walk` (G4).

### Tahap 3 — Integrasi `rig-film.json` & Tool Loop Agent Native
* **Modul baru/ubah:**
  * Sambungkan `CharacterDesignSpec` ke `core/aetheria-engine/` melalui path guard (`resolve_isolated_path`, isolasi workspace §4).
  * Tambahkan tool `rig_design_preview` di harness agen dengan allowlist peran (`tool/profiles.rs`) dan dokumen kosakata ringkas (`<= 1.800` token).
* **Verifikasi & E2E:**
  * `cargo test --workspace`, `npm run typecheck`, `npm run build`, `(cd apps && npx vitest run)`.
  * E2E API terhadap engine hidup (`GET /api/health` -> `healthy: true`): kirim desain JSON valid (jalur sukses: preview PNG + metrik) dan JSON berbahaya/traversal (jalur gagal: pesan `[PERIKSA]`, tanpa crash), dijalankan 2× berturut-turut.

### Tahap 4 — Evaluasi LLM Terkontrol & Polish Studio UI
* **Lingkup:**
  * Jalankan uji `N = 3` karakter × 2 kondisi (0-round vs 1–2 round visual feedback) menggunakan protokol praregistrasi (hanya setelah persetujuan anggaran owner).
  * Opsional: integrasi preview karakter 3D & tombol "Edit Bagian/Cat" di panel Studio (`apps/src/components/studio/`).

---

## 5. Aturan & Batasan Keras (Patuh `AGENTS.md`)

1. **Tanpa dependensi berat baru:** seluruh geometri, modifier, dan rasterisasi 2D tetap pure-Rust menggunakan crate yang sudah ada (`glam`, `tiny-skia`, `wgpu`, `image`, `serde`) yang kompatibel dengan lisensi `GPL-3.0-or-later`.
2. **Kompatibilitas mundur (G7):** semua fitur shader painterly dan modifier bersifat *opt-in*; scene `3d-stickman` / `aria` / `.glb` yang sudah ada wajib tetap menghasilkan hash render identik.
3. **Anti-panic & keamanan (G2 + §4):** seluruh JSON dari LLM atau pengguna dianggap tidak tepercaya; validasi ketat sebelum alokasi/render, tanpa `unwrap()`/`expect()` di jalur I/O & parsing, dan semua path aset melewati path guard.
4. **Mode build harian:** selalu gunakan build debug incremental (`cargo test`, `npm run build:engine`), dilarang memakai `--release` untuk iterasi harian/E2E.
5. **Catatan berkas eksperimen:** berkas `core/aetheria-rig/examples/overalls_girl_3d.rs` adalah prototipe eksplorasi pra-Tahap 1 dan tidak di-commit sebelum diputuskan apakah dijadikan fixture uji Tahap 1 atau dihapus.
