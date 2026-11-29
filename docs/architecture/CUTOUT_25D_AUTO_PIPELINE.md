# Desain Arsitektur: Pipeline Otomatis 2.5D Cut-Out (Paste Gambar -> Karakter Bergerak)

> **Status:** Blok 1 selesai & terverifikasi (Blok 2–3 menunggu pembahasan lanjut)  
> **Baseline repo:** `f09fb37` (`aetheria-rig` + `aetheria-engine`)  
> **Tujuan:** User cukup **paste 1 gambar karakter** di chat AetheriaNexus, lalu di balik layar sistem otomatis membuat potongan *cut-out*, memasangnya ke 22 tulang `aetheria-rig`, dan merender contoh video gerak (mocap + gestur) tanpa menanyakan langkah teknis ke user.

---

## 1. Alur End-to-End (Invisible Pipeline)

```mermaid
flowchart TD
    A["User paste 1 gambar di chat"] --> B{"Vision LLM cek gambar"}
    B -- "Sudah lembar cut-out terpisah" --> D["rig_studio: cutout_slice"]
    B -- "Masih gambar karakter utuh" --> C["Tool generate_image (1x, pakai gambar user sbg referensi)"]
    C --> D
    D["Rust: hapus background polos + deteksi komponen terpisah -> PNG + grid bernomor"] --> E["Vision LLM petakan ID potongan -> BoneId + Z-order"]
    E --> F["rig_studio: cutout_bind -> simpan karakter cutout-rig.json"]
    F --> G["LLM tulis rig-film.json (hide_mannequin_body + clip_id mocap + wave)"]
    G --> H["rig_studio: qa + render MP4 lokal (~6 detik GPU)"]
    H --> I["Video contoh gerak tampil otomatis di Studio Preview"]
```

---

## 2. Fondasi yang Sudah Ada di `aetheria-rig` (Tinggal Dipakai Ulang)

Kita **tidak membangun dari nol**; sebagian besar mesin intinya sudah ada dan teruji:

1. **Penghapus latar belakang polos (`core/aetheria-rig/src/sprite_clip.rs`):**
   - `detect_corner_key_rgb` + `soft_matte_key_frame` sudah ada untuk mengubah latar krem/putih/hijau polos menjadi alpha transparan dengan transisi tepi halus.
2. **Penempelan & pelenturan potongan 2.5D ke tulang (`core/aetheria-rig/src/skin25d.rs` & `mannequin.rs`):**
   - `ActorSpec.hide_mannequin_body: true` menyembunyikan tubuh kapsul 3D bawaan tetapi tetap menjalankan **22 tulang + IK kaki + mocap (`clip_id`)**.
   - `RigAttachmentSpec` sudah mendukung `target` (nama `BoneId`), `image` (PNG transparan), `size`, `offset`, `rotation_deg`, dan **`skin_bones`** (2.5D Linear Blend Skinning untuk melenturkan lengan/kaki saat menekuk).
3. **Gerak mocap nyata berlisensi aman (`motion_library.json` + `bvh_retarget.rs`):**
   - 7 klip aktif S2 (`100STYLE`) & S3 (`CMU`) siap dipakai lewat `TimelineBeat.clip_id`, plus layering `upper: "wave"` di atas mocap.

---

## 3. Rincian 3 Blok yang Akan Dibangun

### Blok 1 — `cutout_ingest` & 2.5D Puppet Rigging (`core/aetheria-rig/src/cutout_rig.rs`)

Modul baru (target ≤ ~350 baris, pure-Rust, tanpa dependensi baru, tanpa Blender):

1. **Tahap 1 — `cutout_slice` (Auto-potong lembar cut-out):**
   - Input: path gambar lembar cut-out (`.png`/`.jpg`/`.webp`).
   - Langkah Rust:
     1. Deteksi warna latar dari 4 sudut (`detect_corner_key_rgb`) -> terapkan *soft matte keying* + *spill/fringe cleanup* agar pinggiran garis tinta tetap tajam tanpa halo krem.
     2. Jalankan *connected-component labeling* (BFS/Union-Find 8-tetangga) pada piksel alpha `> 20` untuk menemukan tiap pulau/potongan terpisah, gabungkan serpihan kecil yang terlalu dekat (mis. daun kecil dekat saku), lalu *crop* ketat dengan padding `4 px`.
     3. Simpan setiap potongan menjadi `part_01.png`, `part_02.png`, ... di folder karakter workspace (`characters/<slug>/parts/`).
     4. Bangkitkan **1 gambar preview bernomor (`parts_grid.png`)** dengan kotak & label `#1`, `#2`, `#3`, ... agar Vision LLM bisa memetakan tiap potongan dengan akurasi mendekati 100% (jauh lebih akurat daripada menebak bagian tubuh hanya dari ukuran/posisi kotak!).
2. **Tahap 2 — `cutout_bind` (Pasang ke tulang + Pivot + Z-Order):**
   - Input: pemetaan ringkas `{ "1": "Head", "2": "SpineUpper", "3": "UpperArmL", ... }` + opsional `pivot` (`"top"`, `"center"`, `"bottom"`, atau `[u, v]` dalam `0..1`) + `zOrder`.
   - Default Z-order anatomis (tampak depan / 3/4):
     - Belakang -> Depan: `UpperArmR/L (belakang)` -> `Thigh/Shin/Foot (belakang)` -> `Pelvis / SpineUpper` -> `Thigh/Shin/Foot (depan)` -> `Head` -> `UpperArm/ForeArm (depan)` -> `Accessories (tas/syal)`.
   - Perbaikan penting pada render 2.5D di `mannequin.rs` / `cutout_rig.rs`:
     - **Pivot sendi kustom (`pivot: [0.5, 0.15]`):** agar lengan berputar pada bahu (ujung atas potongan), betis berputar pada lutut, dan sepatu berputar pada pergelangan — bukan berputar di tengah gambar!
     - **Skala otomatis proporsional terhadap tinggi tulang (`auto_fit_bone_length`):** panjang potongan paha/betis/lengan otomatis disesuaikan dengan panjang tulang `RigProportions` sehingga tidak ada celah atau tumpang tindih berlebihan saat berjalan.
     - **Pengurutan Z-depth deterministik** (`depth_bias` kecil per layer) agar tidak terjadi *z-fighting* antar lapisan PNG transparan di GPU `wgpu`.
3. **Dukungan Multi-Angle Swap (Fase Lanjutan / Opsional):**
   - Struktur `cutout-rig.json` sejak awal mendukung `views: { "front": [...], "side": [...] }`.
   - Jika hanya ada `front`, seluruh sudut memakai `front`. Jika nanti ada `side`, `RigScene` otomatis menukar set potongan saat `|yaw_relatif_kamera| > 55°` (dan *mirror X* otomatis untuk sisi kiri vs kanan!).

---

### Blok 2 — Tool `generate_image` (`core/aetheria-engine/src/tool/generate_image.rs`)

Dibutuhkan **hanya ketika** user men-paste **gambar karakter utuh** (bukan lembar cut-out yang sudah terpisah) atau meminta membuat karakter dari teks:

1. **Antarmuka tool:**
   - `prompt`: deskripsi karakter / instruksi layout cut-out.
   - `referenceImagePath` *(opsional)*: path gambar karakter yang di-paste user (agar gaya cat air, wajah, topi, baju tetap 100% konsisten!).
   - `preset`: `"cutout_front"` | `"cutout_side"` | `"backdrop"` | `"custom"` (preset `"cutout_front"` otomatis menyuntikkan aturan layout: *solid flat cream background `#F8F5E8`, wide spacing between limbs, clean black ink outlines, separated head/torso/upper-arms/forearms-with-hands/thighs/shins/boots, zero overlapping parts, no text/labels*).
   - `outputPath`: path relatif di dalam workspace terisolasi (`characters/<slug>/sheet_front.png`).
2. **Routing provider & batas jujur:**
   - Menggunakan kredensial provider yang sudah terhubung di `cred_store` (prioritas: Gemini native image generation / OpenAI image edit endpoint).
   - **Tidak ada model lokal berat di Intel UHD 620** — bila user belum menghubungkan provider yang mendukung image-gen, tool mengembalikan error jelas (`"Provider aktif belum mendukung pembuatan gambar; silakan unggah lembar cut-out langsung atau hubungkan provider Gemini/OpenAI"`).

---

### Blok 3 — Orkestrasi Otomatis di Agen (`RIG_API.md` & System Prompt)

Agar user tidak perlu tahu alur teknis atau menjawab pertanyaan berulang:

1. Saat user men-paste gambar karakter di chat dengan maksud menganimasikan/menggerakkan (atau langsung paste tanpa detail teknis):
   - Agen otomatis memeriksa gambar via vision:
     - **Sudah lembar cut-out?** -> langsung `cutout_slice` -> lihat `parts_grid.png` -> `cutout_bind` -> tulis `rig-film.json` -> `render`.
     - **Masih karakter utuh?** -> langsung `generate_image(preset: "cutout_front", referenceImagePath: ...)` -> `cutout_slice` -> lihat `parts_grid.png` -> `cutout_bind` -> tulis `rig-film.json` -> `render`.
2. **Default contoh gerak otomatis** (tanpa bertanya jika user tidak menyebut adegan spesifik):
   - Video 5–6 detik 9:16: **idle lembut -> melambai menyapa -> jalan pendek (`clip_id: "s2_walk_neutral"`) -> berhenti tersenyum**, langsung dirender dan ditampilkan di Studio Preview.
3. **Penghematan ulang (Character Cache):**
   - Hasil potongan tersimpan di `characters/<slug>/cutout-rig.json` sehingga untuk video ke-2, ke-3, dst. dengan karakter yang sama, **tidak perlu `generate_image` atau `cutout_slice` lagi** — 100% lokal gratis di Rust!

---

## 4. Batasan Jujur & Mitigasi

| Tantangan | Kondisi Jujur | Mitigasi yang Dirancang |
|---|---|---|
| **Sudut kamera 1 lembar (`front` saja)** | Bagus untuk tampak depan & 3/4 ringan; jika diputar 90° ke samping penuh akan terlihat tipis/gepeng. | Default kamera untuk karakter 1-view dikunci ke depan / 3/4 (`angle_deg` antara `-28°..+28°`). Untuk putaran samping penuh, tambah 1 lembar `cutout_side`. |
| **Ekspresi wajah & kedip pada cut-out** | Potongan kepala dari gambar 2D bersifat statis (mata tidak otomatis berkedip & mulut tidak otomatis terbuka). | Fase 1: kepala bergerak/miring/mengangguk natural mengikuti tulang `Head`. Fase 2 (opsional): overlay mata/mulut terpisah atau swap 2–3 variasi wajah (`neutral`, `blink`, `smile`, `talk`). |
| **Kualitas gambar cut-out hasil image-gen** | Kadang image-gen menggabungkan lengan atas+bawah atau membuat jumlah bagian tidak selalu tepat 13 potong. | Justru karena itu `cutout_slice` memakai **connected-components + `parts_grid.png` bernomor** lalu Vision LLM memetakan secara dinamis (kalau lengan jadi 1 potong utuh -> ikat dengan `skin_bones: ["UpperArmL", "ForeArmL"]` agar tetap bisa menekuk di siku!). |
| **Biaya & ketersediaan image-gen** | Mengubah gambar karakter utuh -> lembar cut-out butuh 1× panggilan API image-gen (tidak bisa dari kode Rust murni). | Hanya dipanggil 1× saat karakter baru dibuat; jika user paste lembar cut-out langsung, 0 panggilan image-gen. |

---

## 5. Audit Sumber Kode Blender & Rencana Adaptasi ke Rust + WGSL

Bagian ini merangkum hasil pembacaan langsung terhadap kode sumber `blender/blender` (`main`, lisensi `SPDX-License-Identifier: GPL-2.0-or-later`) dan perbandingan celah (*gap*) dengan implementasi `core/aetheria-rig/src/` saat ini.

> **Kepatuhan Lisensi & Kebersihan Kode:** AetheriaNexus berlisensi **GPL-3.0-or-later** (`AGENTS.md §3.2`), yang kompatibel penuh dengan **GPL-2.0-or-later** milik Blender. Kita **tidak menyalin-tempel blok C++ Blender** mentah ke dalam repo, melainkan mengekstrak rumus matematika, invarian numerik, dan pola arsitekturnya untuk diimplementasikan ulang secara idiomatik di **Rust + WGSL** dengan atribusi file sumber Blender.

### 5.1 Matriks Keputusan Komponen Blender -> `aetheria-rig`

| Area Blender & File Sumber Asli | Kondisi `aetheria-rig` Saat Ini | Keputusan | Target Modul `aetheria-rig` |
|---|---|---|---|
| **Dual Quaternion Skinning (DQS)**<br>`blenkernel/intern/armature_deform.cc`<br>`blenlib/intern/math_rotation_c.cc` | `skin25d.rs` & `gltf_actor.rs` baru memakai Linear Blend Skinning (LBS), rawan penyusutan volume (*candy-wrapper*) saat siku/lutut menekuk tajam. | **ADAPTASI PENUH** | `skin25d.rs` (prioritas untuk lengan/kaki/torso 2.5D), lalu `gltf_actor.rs` |
| **Anisotropic Kuwahara GPU**<br>`compositor/shaders/compositor_kuwahara_anisotropic*.glsl`<br>`nodes/composite/nodes/node_composite_kuwahara.cc` | `renderer.rs` baru punya 4x MSAA forward toon + inverted hull (`toon.wgsl`, `outline.wgsl`), belum ada post-process *painterly* / sapuan kuas. | **ADAPTASI PENUH** (opsional per preset) | Shader baru `shaders/kuwahara.wgsl` + pass pos-render di `renderer.rs` |
| **F-Curve Stepped & Noise**<br>`blenkernel/intern/fmodifier.cc`<br>`blenkernel/intern/fcurve.cc` | `fcurve.rs` sudah punya `eval_cubic_bezier` anti-rewind (`cx1/cx2` di-clamp) + `anime_stepped_fps` global di `scene.rs` L181; belum ada `stepped_offset` per beat/aktor & modifier `Noise`. | **ADAPTASI KONSEP** | `fcurve.rs`, `motion.rs`, `scene.rs` |
| **AnimRig Action/Layer/Slot**<br>`animrig/ANIM_action.hh` | `motion.rs` & `scene.rs` sudah memisahkan layer `base` mocap, `upper` gesture (fade `0.18s`), `hand_pose`, dan `expr`. Celah kecil: layer khusus aksesori & *override mask*. | **SUDAH ADA** (perkaya bertahap) | `motion.rs`, `cutout_rig.rs` |
| **Grease Pencil Layering 2.5D**<br>`blenkernel/intern/grease_pencil.cc` | `mannequin.rs` mengirim `DrawKind::FacePatch` tanpa pengurutan layer eksplisit; `face_pipeline` di `renderer.rs` memakai `cull_mode: Face::Back` (rawan hilang jika part di-mirror). | **ADAPTASI KONSEP** | `cutout_rig.rs`, `renderer.rs` |
| **IK Solver (`SDLS` & Pole Vector)**<br>`intern/iksolver/intern/IK_QJacobianSolver.cpp`<br>`IK_QJacobian.cpp` | `ik.rs` sudah punya analitik 2-Bone IK (`solve_two_bone_ik` + pole vector) dan CCD N-bone (`solve_ccd_ik_chain`). Cukup tambah *soft reach damping* mendekati batas rentang tanpa perlu matriks SVD `SDLS` yang berat. | **SUDAH ADA** (+ damping ringan) | `ik.rs` |
| **Shader to RGB (EEVEE)**<br>`nodes/shader/nodes/node_shader_shader_to_rgb.cc` | Fungsi cel-ramp dari pencahayaan sudah dikerjakan langsung oleh `shaders/toon.wgsl` (`smoothstep` N·L + rim + highlight). Untuk cut-out 2D, lukisan asli dipertahankan lewat tint cahaya halus (seperti `FacePatch`). | **SUDAH ADA** | `shaders/toon.wgsl` |
| **Line Art CPU Occlusion**<br>`modifiers/intern/lineart/MOD_lineart.hh` | Deteksi tepi & raycast oklusi CPU per segitiga 3D dirancang untuk mesh poligon kompleks; cut-out 2.5D sudah membawa garis tinta asli dari ilustrasi, dan mesh 3D sudah memakai GPU Inverted Hull (`outline.wgsl`). | **SKIP** | — |

---

### 5.2 Blueprint Algoritma Exact untuk Implementasi

#### A. Dual Quaternion Skinning (DQS) untuk `skin25d.rs` (dari `armature_deform.cc` & `math_rotation_c.cc`)

Saat potongan lengan atau kaki 2.5D dibentangkan menjadi grid segitiga (`build_skinned_attachment_mesh`), LBS menginterpolasi matriks transformasi secara linear sehingga sendi menyusut ke dalam saat ditekuk ≥90°. Blender mengatasinya di `BoneDeformDualQuaternionMixer` (`armature_deform.cc` L159–195) dan `math_rotation_c.cc` (L2002–2249):

1. **Konversi Transformasi Tulang -> Dual Quaternion (`mat4_to_dquat`):**
   - Untuk matriks skinning tulang `M_skin = T_posed * T_rest^-1` (dengan rotasi unit `q = (w, x, y, z)` dan translasi `t = (tx, ty, tz)`):
   - Bagian real: `q_r = q`
   - Bagian dual:
     - `q_d.w = -0.5 * (tx*qx + ty*qy + tz*qz)`
     - `q_d.x =  0.5 * (tx*qw + ty*qz - tz*qy)`
     - `q_d.y =  0.5 * (-tx*qz + ty*qw + tz*qx)`
     - `q_d.z =  0.5 * (tx*qy - ty*qx + tz*qw)`
2. **Penjumlahan Berbobot dengan Koreksi Antipodal (`add_weighted_dq_dq`):**
   - Sebelum menjumlahkan `w_i * dq_i` ke akumulator `dq_sum`, **wajib** cek tanda dot-product:
     - Jika `dot(dq_i.q_r, dq_sum.q_r) < 0.0`, balik tanda `w_i = -w_i`.
     - *Mengapa penting:* quaternion `q` dan `-q` mewakili rotasi yang sama, tapi tanpa pembalikan tanda, vertex di antara dua tulang berputar jauh 360° (robek).
3. **Normalisasi & Transformasi Posisi/Normal (`normalize_dq` + `mul_v3m3_dq`):**
   - Bagi `dq_sum` dengan `tot_weight`, lalu hitung `len2 = dot(dq_sum.q_r, dq_sum.q_r)`.
   - Rekonstruksi vektor translasi hasil interpolasi `t_out` dari `(q_r, q_d)` dan matriks rotasi `M(q_r)`, lalu `p_posed = (M * p_rest + t_out) / len2` dan `normal_posed = normalize(M * n_rest)`.
   - *Skala non-seragam (opsional):* jika kelak cut-out memakai *squash & stretch*, Blender memisahkan matriks skala `S` terlebih dahulu di sekitar titik pivot vertex (`add_weighted_dq_dq_pivot`, fix bug `#32022`/`#100373`), baru merotasi dengan dual quaternion agar deformasi tetap mulus.

#### B. Anisotropic Kuwahara Post-Process WGSL (dari `compositor_kuwahara_anisotropic*.glsl` & `node_composite_kuwahara.cc`)

Digunakan sebagai **filter cat minyak / kuas opsional** pada tahap akhir `renderer.rs` (terutama agar latar 3D/properti menyatu dengan gaya lukisan Ghibli, atau memberi sentuhan *painterly* ringan saat `kuwahara_radius > 0`):

1. **Pass 1 — Structure Tensor + Gaussian Smoothing (`uniformity`, default `4` px):**
   - Hitung turunan parsial RGB `(Ix, Iy)` memakai kernel gradien simetris rotasional Kyprianidis 2011 (`corner_weight = 0.182`, `center_weight = 1.0 - 2.0 * 0.182 = 0.636`).
   - Simpan `vec4(dot(Ix, Ix), dot(Ix, Iy), dot(Ix, Iy), dot(Iy, Iy))` lalu haluskan dengan blur separabel beradius `uniformity`.
2. **Pass 2 — Orientasi Elips, 8 Sektor Polinomial, & Sharpness:**
   - Dari tensor terhalus `(dxdx, dxdy, dydy)`:
     - `λ1, λ2 = (dxdx + dydy)/2 ± sqrt((dxdx - dydy)^2 + 4*dxdy^2)/2`
     - `eigenvector = normalize(vec2(λ1 - dxdx, -dxdy))` -> arah sapuan kuas dominan.
     - Anisotropi `A = (λ1 + λ2 > 0) ? (λ1 - λ2) / (λ1 + λ2) : 0`.
   - Pemetaan parameter dari `node_composite_kuwahara.cc`:
     - `ecc_internal = 1.0 / max(0.01, eccentricity_ui)` (default UI `1.0`, rentang `[0..2]`).
     - Lebar/tinggi elips kuas: `w_fac = (ecc_internal + A) / ecc_internal`, `width = radius * w_fac`, `height = radius / w_fac`.
     - `sharpness_internal = sharpness_ui * sharpness_ui * 16.0` (default UI `1.0` -> `16.0`).
   - Evaluasi **8 sektor overlap polinomial** (memanfaatkan simetri cermin `j >= 0` untuk memproses piksel `+ (i,j)` dan `- (i,j)` dalam satu iterasi, plus pendekatan polinomial derajat-5 `radial_falloff(d^2)` pengganti `exp(-π * d^2)`):
     - Bobot akhir tiap sektor: `weight_k = 1.0 / pow(max(0.02, std_dev_k), sharpness_internal)`.
3. **Catatan Khusus untuk Cut-Out 2.5D & Performa Intel UHD 620:**
   - **Jangan terapkan radius besar (`6.0` px) secara membabi-buta pada wajah/tinta cut-out 2D** yang sudah memiliki tekstur lukisan asli, karena detail mata & garis tipis bisa ikut luntur. Gunakan:
     - `radius = 0` (mati) untuk mempertahankan 100% lukisan asli cut-out, **atau** `radius = 1.5..2.2` khusus latar 3D/video preset `"oil_paint"` dengan *alpha/luminance edge preserve*.
   - Optimasi simetri cermin + unroll 8 sektor dari shader Blender membuat pass WGSL ini sangat ringan untuk GPU terintegrasi (`~1–2 ms` di 720p/1080p pada radius kecil).

#### C. Stepped Timing & Organic Noise F-Modifiers (dari `fmodifier.cc`) + Layering 2.5D (dari `grease_pencil.cc`)

1. **Stepped Time dengan Offset (`fcm_stepped_time`, `fmodifier.cc` L958–989):**
   - `snapblock = floor((evaltime - offset) / step_size)` -> `t_snapped = snapblock * step_size + offset`.
   - Memperkaya `anime_stepped_fps` di `scene.rs`: tiap aktor atau properti bisa punya `step_offset` berbeda pada *on-2s* (`12 fps`) agar gerak dua karakter tidak pernah jatuh di frame kaku yang sama persis.
2. **Noise F-Modifier (`fcm_noise_evaluate`, `fmodifier.cc` L821–874):**
   - Blender menambahkan offset konstanta emas `0.61803398874` sebelum memanggil `fbm((evaltime - offset) / size + 0.61803398874, phase)` supaya nilai pada frame bilangan bulat tidak selalu 0.
   - Cocok untuk memberi *micro-breathing* pada dada/kepala dan goyangan kamera tipis pada mode cut-out saat pose sedang *hold*.
3. **Aturan Layer 2.5D (`grease_pencil.cc` L1610–1656 & `renderer.rs`):**
   - Mengadopsi konsep atribut layer `GreasePencil`: tiap `CutoutPart` menyimpan `parent_bone`, `z_order` (urutan render deterministik belakang -> depan), `opacity`, `tint`, dan opsional `mask_layer` (mis. bayangan/blush mengikuti alpha layer wajah/kulit).
   - **Perbaikan wajib di `renderer.rs` (`face_pipeline`):** saat memutar/memantulkan potongan cut-out (`scale_x = -1` untuk membalik tangan kiri/kanan), `cull_mode: Some(wgpu::Face::Back)` akan membuat quad terbalik menghilang. Pipeline khusus 2.5D cut-out harus memakai `cull_mode: None` dan diurutkan berdasarkan `(z_order, view_depth)` sebelum *draw call*.

---

## 6. Poin Diskusi Sebelum Mulai Coding

Silakan pilih/komentari poin di bawah supaya arah implementasinya pas dengan yang kamu mau:

1. **Cakupan Fase 1 dulu:** Apakah kita mulai dengan **Blok 1 (`cutout_ingest` + pivot sendi + DQS `skin25d.rs` + Z-layering di `aetheria-rig`)** dan langsung mengujinya pada **gambar cut-out gadis Ghibli yang barusan kamu kirim** (render demo video 5 detik) sebelum masuk Blok 2 (`generate_image`) dan filter opsional `kuwahara.wgsl`?
2. **Perilaku saat user paste gambar karakter utuh:**
   - **Opsi A (Otomatis penuh):** langsung generate **1 lembar depan saja** (hemat 1× call API, cepat, kamera otomatis depan/3/4).
   - **Opsi B (Otomatis 2 sudut):** langsung generate **lembar depan + lembar samping** (2× call API, sedikit lebih lama, tapi karakter bisa berjalan tampak samping 90° seperti video referensimu).
3. **Wajah karakter cut-out:** untuk awal, cukup **kepala utuh ikut gerak/miring/angguk** (100% menjaga lukisan asli tanpa risiko gambar mata/mulut bertabrakan), atau mau sekalian rencanakan fitur **kedip/mulut bicara** di fase berikutnya?
4. **Provider `generate_image` di Blok 2:** provider apa yang kamu pakai sehari-hari di AetheriaNexus (mis. **Gemini / Google**, **OpenAI**, atau bridge tertentu) agar endpoint image-gen yang kita bangun pertama langsung cocok dengan akunmu?
5. **Mode otomatis tanpa bertanya:** apakah otomatis langsung merender video contoh 5 detik setiap kali user paste gambar karakter di chat, atau hanya saat user mengetik kata pemicu ringan (mis. *"gerakkan"*, *"buat video"*, *"animasikan"*) agar paste gambar biasa (mis. screenshot bug/UI) tidak salah dikira karakter?

---

## 7. Lanjutan Diskusi: LLM Menggambar Bentuk, Auto-Bone & Zero-Math JSON

Untuk memperluas sistem agar LLM dapat berperan layaknya arsitek/produser di Blender (menggambar 2D/3D secara prosedural, membuat tulang kustom + *auto-weight*, melenturkan kain/rambut berbasis pin, dan memverifikasi siluet terhadap referensi) cukup dengan JSON deklaratif tanpa menghitung matematika rumit — lihat hasil audit lengkap `anicraft`, `solidcraft`, `texturecraft`, dan `blender` beserta rancangan modulnya di **[LLM_CREATIVE_JSON_ARCHITECTURE.md](LLM_CREATIVE_JSON_ARCHITECTURE.md)**.
