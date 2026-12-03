# Audit Tiga Repo Pipeline Aset dan Gerak: reference-to-game, klad, anymove

> **Status:** riset / proposal. Tidak ada repo eksternal yang di-clone, dijalankan, atau dijadikan dependency pada laporan ini.
>
> **Baseline Aetheria:** commit `b0234d1` (`feat(rig): implement character sheet split, centerline/auto-mirror hull, skinned GLB auto-rig, and 5-view cutout`, 2026-12-03). Line number Aetheria mengacu pada commit ini; line number dapat bergeser setelah perubahan berikutnya.
>
> **Snapshot repo eksternal:** 2026-12-03. Commit yang diaudit tercatat di [§11](#11-referensi).
>
> **Fokus:** menilai apa yang benar-benar dilakukan tiga repo ini, lisensinya, dan bagian mana yang layak diadopsi secara konseptual untuk pipeline aset/gerak Aetheria — terutama masalah sheet karakter multi-view menjadi aset yang bisa bergerak.
>
> **Batas bukti:** penilaian berasal dari README, dokumen, skill, dan source code yang dipublikasikan pada commit tertentu. Tidak ada benchmark lokal, eksekusi model, atau verifikasi kualitas artistik.

**Daftar isi:** [Ringkasan](#1-ringkasan-eksekutif) · [Ruang lingkup](#2-ruang-lingkup-metode-dan-batas-bukti) · [Profil](#3-profil-singkat-tiga-repo) · [reference-to-game](#4-reference-to-game-kontrak-produksi-dan-bukti) · [klad](#5-klad-data-gambar-2d-yang-bisa-diedit-agent) · [anymove](#6-anymove-motion-capture-dari-video-ai) · [Sintesis](#7-sintesis-posisi-ketiganya-di-pipeline-aetheria) · [Rekomendasi](#8-gap-dan-rekomendasi-untuk-aetheria) · [QA](#9-qa-dan-acceptance-jika-diadaptasi) · [Risiko](#10-risiko-dan-keputusan-terbuka) · [Referensi](#11-referensi) · [Lampiran](#12-lampiran)

---

## 1. Ringkasan eksekutif

Ketiga repo tidak bersaing di lapisan yang sama:

| Repo | Lapisan | Input → output | Nilai utama untuk Aetheria |
|---|---|---|---|
| **reference-to-game** | Workflow agent + kontrak produksi | Referensi gambar/video/sheet/model → game Three.js yang bisa dimainkan | Disiplin bukti, kontrak aset, pemilihan representasi |
| **klad** | Authoring 2D + rig 2D | Gambar/agent strokes → lukisan, sprite, animasi 2D, ekspor Godot | Data gambar deterministik, parts, bones, weights, pose, clips |
| **anymove** | Motion capture 3D | Rigged GLB + video AI dua kamera → animasi GLB | Kontrak dua-view metrik, QA reprojeksi, pipeline gerak non-human |

Kesimpulan utama:

1. **Tidak ada satu pun repo yang mengubah sheet multi-view menjadi mesh 3D ber-rig secara otomatis.** `reference-to-game` bahkan memperingatkan agar tidak mengirim sheet penuh ke endpoint image-to-3D single-object dan berharap mendapat rig yang layak. `klad` hanya 2D. `anymove` membutuhkan mesh yang sudah di-rig.
2. **`anymove` paling dekat dengan “gerak”**, tetapi bukan “sheet → 3D”. Ia memulai dari creature GLB yang sudah punya skeleton, lalu menghasilkan animasi dari video. Biayanya GPU NVIDIA, Blender, kunci fal, dan sekitar $3 per gerakan yang layak.
3. **`klad` paling relevan untuk jalur 2.5D cutout.** Model datanya menyimpan stroke, fill, layer, bone, weight, pose, dan clip sebagai data yang bisa diedit agent — bukan piksel yang diratakan. Ini cocok untuk pipeline cutout Aetheria, tetapi lisensinya bukan open source.
4. **`reference-to-game` paling relevan untuk tata kelola aset.** Kontrak `style.json`, `assets.json`, `review.json`, hash sumber, dan `validate --release` bisa diadaptasi menjadi manifest aset Aetheria tanpa mengambil kode atau dependensinya.
5. **Nilai teknis terbesar `anymove` adalah kontrak dua-view-nya:** dua kamera ortografis dalam satu frame, sumbu vertikal yang sama, skala metrik yang sama. Ini memperkuat kontrak alignment yang sudah dimiliki `sheet_split`/`visual_hull` Aetheria dan menunjukkan field metrik yang masih bisa ditambahkan.
6. **Lisensi harus dibedakan per bagian.** `reference-to-game` MIT; `anymove` Apache-2.0 untuk kode tetapi model/video memakai lisensi pihak ketiga; `klad` source-available dengan batas omzet €500.000 dan larangan distribusi. Tidak ada yang boleh di-vendor tanpa review.

Prioritas adopsi yang disarankan:

| Prioritas | Adopsi | Bentuk | Alasan |
|---|---|---|---|
| **P0** | Kontrak aset + bukti | Dokumen/schema, bukan kode | Mencegah klaim aset/rig yang tidak terbukti |
| **P0** | Validasi metrik alignment dua-view | Ekstensi schema `views.json` yang sudah ada | Schema `sheet_split` sudah ada; metrik eksplisit belum lengkap |
| **P1** | Model part/rig 2.5D | Schema terinspirasi klad | Membuka cutout multi-view yang deterministik |
| **P1** | Gate QA gerak | Metrik reprojeksi + view agreement | Menolak clip buruk sebelum masuk pustaka |
| **P2** | Job ledger untuk generasi berbayar | Pola fal adapter | Relevan jika sidecar image-to-3D memakai API berbayar |
| **P3** | Video-to-motion sidecar | Riset terpisah | Berat, butuh GPU, dan bukan blocker sheet |

---

## 2. Ruang lingkup, metode, dan batas bukti

### 2.1 Ruang lingkup

Laporan ini menjawab:

- Apa fungsi nyata tiap repo, bukan hanya judul README.
- Komponen apa yang sudah ada dan apa yang tidak.
- Lisensi dan batas redistribusi.
- Konsep mana yang bisa diadopsi Aetheria, dan mana yang sebaiknya tidak.
- Posisi ketiganya dalam pipeline sheet karakter → aset bergerak.

Laporan **tidak**:

- men-clone atau menjalankan repo;
- memanggil fal, model image-to-3D, atau model video;
- memberi nasihat hukum final;
- mengklaim kualitas visual, kecepatan, atau akurasi yang tidak diukur sendiri.

### 2.2 Metode

1. Membaca README dan dokumen publik pada commit yang tercatat.
2. Membaca skill/agent instructions untuk memahami workflow yang diklaim.
3. Membaca dokumen lisensi dan batas penggunaan.
4. Mencocokkan klaim dengan struktur kode/dokumen yang tersedia.
5. Memetakan hasilnya ke kemampuan Aetheria yang sudah diaudit di [`CHARACTER-SHEET-TO-ANIMATABLE-3D.md`](../../architecture/raster-360/CHARACTER-SHEET-TO-ANIMATABLE-3D.md).

### 2.3 Batas bukti

- Tidak ada eksekusi `reference-to-game`, `klad`, atau `anymove`.
- Tidak ada model atau layanan berbayar yang dijalankan.
- Angka biaya, waktu, dan tingkat kelulusan berasal dari dokumentasi repo, bukan pengukuran ulang.
- Jumlah star/fork/commit adalah snapshot 2026-12-03 dan cepat berubah.
- Klaim kualitas artistik tidak dapat diverifikasi dari README.
- Line number Aetheria mengacu pada `b0234d1`; line number eksternal tidak dikutip karena dokumen dapat berubah.

### 2.4 Istilah

| Istilah | Arti dalam laporan ini |
|---|---|
| **Reference** | Sumber visual/gerak yang menjadi acuan |
| **Sheet** | Lembar berisi beberapa view/pose/ekspresi karakter |
| **Rig** | Skeleton + kontrol + weights untuk menggerakkan mesh/gambar |
| **Skinned mesh** | Mesh 3D yang tiap vertex-nya dipengaruhi bone |
| **Cutout** | Gambar 2D berlapis yang digerakkan bone |
| **Two-view contract** | Aturan dua kamera dengan skala dan sumbu vertikal yang sama |
| **Reprojection error** | Jarak antara joint hasil fit dan joint yang dibaca dari gambar |
| **Root motion** | Perpindahan akar skeleton yang membuat karakter benar-benar berjalan |
| **fal** | Layanan inferensi model berbayar yang dipakai beberapa repo |
| **Provenance** | Asal-usul aset: sumber, model, prompt, seed, lisensi |

---

## 3. Profil singkat tiga repo

### 3.1 Perbandingan

| Aspek | reference-to-game | klad | anymove |
|---|---|---|---|
| Jenis | Agent skill + toolkit | Aplikasi gambar + CLI + MCP | Pipeline riset + agent skills |
| Bahasa utama | Python, JavaScript | Rust | Python, Blender |
| Input | Gambar, video, sheet, model, audio, URL, brief | Perintah gambar/agent, Aseprite, gambar | Creature GLB ber-rig + video AI |
| Output | Game Three.js + kontrak aset | Drawing `.klad`, sprite, video, Godot | Animasi GLB 24 fps |
| 3D reconstruction | Tidak | Tidak | Tidak; butuh mesh yang sudah ada |
| Rigging | Tidak | Rig 2D (bone/weight/pose) | Rig 3D harus sudah ada; fit ke joint |
| Animasi | Implementasi gameplay | Frame, in-between, clip, pose | Motion capture dari video |
| Lisensi | MIT (toolkit) | Source-available, PolyForm | Apache-2.0 (kode) |
| Kematangan | 6 commit, 405 star | 378 commit, 357 star | 12 commit, 703 star |
| Relevansi utama | Kontrak + bukti | 2.5D authoring | Gerak 3D non-human |

### 3.2 Catatan

- **reference-to-game** adalah workflow untuk agent, bukan generator aset otomatis. Kualitas akhir tetap bergantung pada judgment agent dan implementasi game.
- **klad** adalah aplikasi produksi nyata dengan CLI dan format terbuka (MIT), tetapi aplikasinya sendiri tidak open source.
- **anymove** adalah pipeline penelitian yang dipaketkan menjadi skill. Ia punya angka hasil dan batas yang jujur, tetapi membutuhkan hardware dan layanan berbayar.

---

## 4. reference-to-game: kontrak produksi dan bukti

- **Repo:** `gokayfem/reference-to-game`
- **Commit audit:** `6a00e491f578bbfcbdba45f0c7bddf4693016e61` (2026-11-22)
- **Lisensi toolkit:** MIT

### 4.1 Apa yang sebenarnya dilakukan

Ini adalah **skill + CLI + contoh game** untuk mengubah referensi menjadi game Three.js yang bisa dimainkan sambil menjaga identitas visual. Fokusnya bukan menghasilkan gambar, tetapi:

- menetapkan sumber mana yang mengatur tampilan, identitas, mekanik, gerak, dan UI;
- memisahkan fakta yang diamati, inferensi, dan keputusan yang dikarang;
- menjaga gaya sebelum memperbesar scope;
- memverifikasi gameplay nyata, bukan sekadar screenshot.

Repo menyertakan empat game contoh: Jetboat, Jellyworks, Petal Pals, dan Train Battle. Keempatnya bukan benchmark terkontrol; README menyebutnya “worked examples”.

### 4.2 Kontrak yang dipakai

| File | Isi | Relevansi |
|---|---|---|
| `case.json` | Judul, engine, brief, referensi, kebijakan generasi | Mencatat sumber dan batas |
| `style.json` | Palette semantik, identitas, material, lighting, kamera, UI, motion, nonnegotiable | Mencegah style drift |
| `game.json` | Premis, aksi, loop, mekanik, invariant, level, asumsi | Memisahkan aturan dari rendering |
| `assets.json` | Identitas aset, referensi, representasi, status, runtime path | Manifest aset |
| `review.json` | Fingerprint sumber + enam cek + bukti ber-hash | Audit kelengkapan |

CLI-nya menyediakan `freeze` (fingerprint sumber), `evidence` (lampirkan bukti ke satu cek), dan `validate --release` (kelengkapan kontrak, integritas referensi, kesegaran review). Yang dinilai adalah **kelengkapan bukti**, bukan kualitas estetika.

### 4.3 Tools

| Perintah | Fungsi nyata |
|---|---|
| `init` | Menyalin referensi tanpa mengubah, hash, catat URL, buat kontrak |
| `inspect` | Metadata media, preview teks, frame video; format tak didukung dicatat |
| `palette` | Sampling warna dari koordinat gambar, bukan inferensi material |
| `compare` | Perbandingan berlabel tanpa skor kemiripan universal |
| `prompt` | Menulis handoff implementasi dari inventaris case |
| `install-core` | Menyalin helper runtime opsional |
| `review-page` | Viewer offline untuk sumber dan bukti |
| `freeze` | Snapshot manifest + reset signoff |
| `evidence` | Lampirkan file ber-hash + catatan review |
| `validate --release` | Cek kontrak, integritas referensi, kesegaran review |
| `fal-submit` / `fal-status` | Dry-run/eksekusi job fal; status tanpa resubmit |

### 4.4 Bukti yang diklaim

README/EVIDENCE menyebut:

- 25 tes Python lulus;
- 7 tes JavaScript lulus;
- empat game contoh lulus tes masing-masing: 16, 18, 21, 24;
- clean install dan production build untuk keempat contoh;
- tidak ada model berbayar yang dipanggil saat pembuatan atau pengujian toolkit;
- tidak ada evaluasi with/without skill yang terkontrol.

Yang **tidak** dibuktikan:

- fidelity universal untuk semua input;
- kualitas artistik;
- bahwa review benar-benar dilakukan;
- bahwa build lulus berarti gameplay-nya menyenangkan;
- dukungan engine selain Three.js.

### 4.5 Relevansi langsung ke sheet → 3D

Di `skills/reference-to-game/SKILL.md` ada peringatan eksplisit:

> “Do not send a full sheet to a single-object 3D endpoint and expect a usable rig.”

Dan di `references/asset-production.md`:

> “If the object needs independent limbs, generation of one static mesh does not provide a rig.”

Ini mendukung kesimpulan laporan sheet sebelumnya:

- sheet multi-view bukan input yang cocok untuk endpoint image-to-3D single-object;
- mesh statis tidak otomatis punya skeleton;
- perlu keputusan representasi: sprite, cutout 2.5D, mesh 3D, atau hybrid.

Tabel representasi di dokumen itu juga relevan:

| Kebutuhan | Pendekatan yang disarankan | Acceptance runtime |
|---|---|---|
| Karakter painted dengan kamera tetap | Turnaround transparan + strip animasi | Wajah/kostum/proporsi konsisten; kaki sejajar; tanpa fringe alpha |
| Prop/vehicle free-view | Isolasi referensi → image-to-3D → cleanup | Skala, siluet, view belakang, normal, material, pivot, socket |
| Environment berulang | Modular kit + placement + atlas | Tidak repetitif, transisi valid, collision clearance, LOD |
| UI | Ikon/vektor/raster konsisten | Terbaca di ukuran nyata, background transparan |
| Motion reference | Studi animasi pendek | Referensi saja; implementasi action-driven, bukan memutar video |

### 4.6 Yang layak diadopsi

**Yang layak diadopsi, dengan tautan ke sumber kode/dokumen:**

- **Manifest aset + provenance:** kontrak [`assets.json` dan berkas case](https://github.com/gokayfem/reference-to-game/blob/6a00e491f578bbfcbdba45f0c7bddf4693016e61/skills/reference-to-game/references/cli.md#files), kebijakan representasi aset [`asset-production.md`](https://github.com/gokayfem/reference-to-game/blob/6a00e491f578bbfcbdba45f0c7bddf4693016e61/skills/reference-to-game/references/asset-production.md).
- **Validasi/fingerprint/review:** implementasi [`core.py`](https://github.com/gokayfem/reference-to-game/blob/6a00e491f578bbfcbdba45f0c7bddf4693016e61/skills/reference-to-game/scripts/r2g/core.py) dan [`r2g.py`](https://github.com/gokayfem/reference-to-game/blob/6a00e491f578bbfcbdba45f0c7bddf4693016e61/skills/reference-to-game/scripts/r2g.py).
- **Job ledger generation:** adapter [`fal.py`](https://github.com/gokayfem/reference-to-game/blob/6a00e491f578bbfcbdba45f0c7bddf4693016e61/skills/reference-to-game/scripts/r2g/fal.py) dan panduan [`references/fal.md`](https://github.com/gokayfem/reference-to-game/blob/6a00e491f578bbfcbdba45f0c7bddf4693016e61/skills/reference-to-game/references/fal.md).

**Tidak:**

- Generator project Three.js — Aetheria punya runtime sendiri.
- Dependensi fal — hanya relevan jika ada anggaran dan kebutuhan.
- Klaim bahwa workflow ini menjamin fidelity.

---

## 5. klad: data gambar 2D yang bisa diedit agent

- **Repo:** `klad-app/klad`
- **Commit audit:** `240f627ca11ff5022a3c0b6bf5281350567182ab` (2026-11-29)
- **Lisensi aplikasi:** PolyForm Internal Use 1.0.0 (source-available, bukan open source)

### 5.1 Apa yang sebenarnya dilakukan

klad adalah aplikasi gambar dan animasi 2D untuk kolaborasi manusia–agent. Manusia menggambar dengan pen; agent menggambar lewat CLI atau MCP pada drawing yang sama. Tidak ada model gambar di dalam klad: agent memutuskan apa yang digambar, klad menyediakan brush, layer, dan timeline.

Yang penting: **setiap goresan disimpan sebagai data**, bukan diratakan menjadi piksel. Stroke menyimpan path, tekanan, brush, dan warna. Fill menyimpan region. Karena itu, hasilnya bisa diedit ulang secara deterministik.

### 5.2 Format dan determinisme

Dokumen `docs/format.md` (MIT) menjelaskan:

- drawing adalah folder `.klad`;
- `doc.json` menyimpan canvas, timeline, palette, layer, drawing, vector node;
- `strokes/<layer>/<cel>.strokes` menyimpan stroke dan fill;
- `brushes/<id>.json` menyimpan brush yang dipakai;
- `weights/<owner>.weights` menyimpan bobot bone;
- format `klad/9`, stroke `KLST` versi 3, brush `klad-brush/1`;
- penulisan atomik (temporary file lalu rename);
- `doc.json` tidak menyimpan revision counter, sehingga edit satu stroke hanya mengubah file stroke itu;
- ID unik dan stabil; drawing bisa hidup di git;
- versi baru wajib membuka drawing lama lewat migrasi, tidak menghapus data.

Ini adalah properti yang sangat berguna untuk pipeline aset Aetheria: **diffable, deterministik, dan bisa diubah oleh agent tanpa merusak seluruh gambar**.

### 5.3 Rig dan animasi 2D

klad mendukung:

- layer `bones` berisi skeleton;
- layer gambar di-attach ke bone;
- layer bisa “bends with bones” dengan weight brush;
- pose per frame;
- IK sederhana untuk limb (bone + parent);
- clip sebagai rentang frame bernama;
- in-between otomatis dari dua key drawing;
- pengecekan arc (kaki yang meluncur, bagian yang tenggelam);
- export sprite sheet, GIF, video, atau Godot `SpriteFrames`.

Namun README menyebut **bones masih preview**; perintah dan perilakunya bisa berubah. Ini bukan rig produksi yang stabil.

### 5.4 Ekspor

klad bisa mengekspor:

- PNG/JPEG/WebP/TIFF;
- PSD dengan layer;
- PDF dengan shape vektor;
- SVG;
- video MP4 (AV1);
- sprite sheet + JSON;
- GIF/WebP animasi;
- Godot: animated sprite, parallax scene, rig, tile set;
- Aseprite bolak-balik;
- pixel art dan tileset.

Untuk Aetheria, yang paling relevan adalah sprite sheet + metadata clip dan ekspor Godot, karena konsepnya mirip dengan `bake_turnaround`/cutout.

### 5.5 Lisensi

Ini bagian yang paling mudah disalahpahami:

| Bagian | Lisensi | Boleh dipakai Aetheria? |
|---|---|---|
| Aplikasi klad (source + build) | PolyForm Internal Use 1.0.0 + additional permissions | Bisa dipakai internal jika omzet < €500.000; **tidak boleh didistribusikan** |
| `docs/format.md` | MIT | Bisa diimplementasikan reader/writer |
| `docs/cli.md` | MIT | Bisa dijadikan referensi interop |
| `docs/skill/` | MIT | Bisa dipakai sebagai skill |
| `crates/client/` | MIT | Bisa dipakai sebagai client |
| Drawing yang dibuat user | Milik user | Bisa dijual/dibagikan |

Batas omzet: perusahaan (termasuk entitas yang dikendalikan/dikontrol) dengan omzet ≥ €500.000 pada tahun pajak sebelumnya membutuhkan company seat per pengguna. Aetheria tidak boleh memasukkan aplikasi klad ke installer atau mendistribusikannya sebagai bagian dari produk.

### 5.6 Batas

- Hanya 2D; tidak ada mesh 3D.
- Tidak ada model gambar; kualitas bergantung pada agent/manusia.
- Aplikasi siap pakai hanya untuk Mac; Windows/Linux harus build sendiri.
- Di Windows pen bekerja lewat Windows Ink, tetapi belum sehalus Mac.
- Bones masih preview; format masih bergerak.
- Tidak ada auto-rig 3D di klad; auto-rig 3D Aetheria adalah fitur terpisah (`auto_rig_hull`).
- Tidak ada segmentasi semantik otomatis dari sheet; agent/manusia tetap harus memisahkan bagian.

### 5.7 Relevansi untuk Aetheria

klad bukan pengganti `cutout_bind`, tetapi model datanya bisa menginspirasi:

| Konsep klad | Padanan Aetheria | Yang bisa dipelajari |
|---|---|---|
| `doc.json` + `strokes` + `weights` | `cutout-rig.json` + `CutoutPartSpec` | Part ID stabil, pivot, layer, weight per part |
| Bones layer + attach | `CutoutPartSpec.target` + `skin_bones` | Hierarki bone dan binding layer |
| Weight brush + automatic | `auto_weight`/skin weights | Weight per bagian, bukan hanya per gambar |
| Pose per frame | `MotionClipDef` + evaluator | Key pose dan clip |
| In-between gambar 2D | Belum ada di Aetheria | Generasi frame antara untuk 2D |
| Clip + export sprite sheet | `bake_turnaround`/runtime atlas | Metadata clip dan timing |
| `klad apply` JSON ops | Belum ada padanan umum | Edit batch deterministik |

Yang **tidak** disarankan:

- Memasukkan aplikasi klad ke Aetheria (lisensi).
- Menganggap klad bisa memecah sheet otomatis (tidak).
- Menganggap rig 2D klad setara rig 3D (tidak).

**Yang layak dipertimbangkan, dengan tautan:**

- Membaca `.klad` sebagai format impor 2D: spesifikasi [`docs/format.md`](https://github.com/klad-app/klad/blob/240f627ca11ff5022a3c0b6bf5281350567182ab/docs/format.md) (MIT); parser/format runtime ada di [`crates/core/src/bundle.rs`](https://github.com/klad-app/klad/blob/240f627ca11ff5022a3c0b6bf5281350567182ab/crates/core/src/bundle.rs) dan integrasi impor di [`crates/cli/src/formats.rs`](https://github.com/klad-app/klad/blob/240f627ca11ff5022a3c0b6bf5281350567182ab/crates/cli/src/formats.rs).
- Mengadaptasi konsep rig 2D: implementasi [`crates/core/src/rig.rs`](https://github.com/klad-app/klad/blob/240f627ca11ff5022a3c0b6bf5281350567182ab/crates/core/src/rig.rs), editor [`crates/app/src/editor/bones.rs`](https://github.com/klad-app/klad/blob/240f627ca11ff5022a3c0b6bf5281350567182ab/crates/app/src/editor/bones.rs), panduan [bones](https://github.com/klad-app/klad/blob/240f627ca11ff5022a3c0b6bf5281350567182ab/docs/guide/bones.md), [animating](https://github.com/klad-app/klad/blob/240f627ca11ff5022a3c0b6bf5281350567182ab/docs/guide/animating.md), dan [CLI commands](https://github.com/klad-app/klad/blob/240f627ca11ff5022a3c0b6bf5281350567182ab/docs/cli.md).
- Menjaga determinisme dan diffability: format memisahkan document, strokes, brushes, dan weights menjadi file terpisah.

**Tidak disarankan:**

- Memasukkan aplikasi klad ke Aetheria (lisensi).
- Menganggap klad bisa memecah sheet otomatis (tidak).
- Menganggap rig 2D klad setara rig 3D (tidak).

---

## 6. anymove: motion capture dari video AI

- **Repo:** `patch-gg/anymove`
- **Commit audit:** `8b42c4818ea702de90edd7f2cb22195b6a34dbf0` (2026-11-12)
- **Lisensi kode:** Apache-2.0

### 6.1 Apa yang sebenarnya dilakukan

anymove mengambil **satu video AI** yang berisi dua kamera ortografis dalam satu frame — depan di kiri, samping di kanan — lalu:

1. membaca joint di kedua view dengan model DINOv2 yang dilatih khusus untuk creature itu;
2. memakai tinggi joint yang sama di kedua view untuk memulihkan 3D;
3. mencocokkan rig ke joint tersebut;
4. mengekspor animasi GLB 24 fps.

Ini **bukan** image-to-3D dan **bukan** auto-rig. Mesh dan skeleton harus sudah ada. Yang diotomatiskan adalah gerak.

### 6.2 Pipeline

| Langkah | Sekali per | Yang terjadi | Output |
|---|---|---|---|
| 1. Mesh | Creature | Gambar → mesh bertekstur; bisa Tripo atau GLB sendiri | `model.glb` |
| 2. Skeleton | Creature | Joint ditempatkan manual di grid view; rig dibangun dan di-skin di Blender | `rigged.blend`, `rig_info.json` |
| 3. Limb colours | Creature | Tiap limb diberi warna unik agar kiri/kanan tidak tertukar | Colour attribute |
| 4. Two cameras | Gerakan | Reference frame + prompt → video MiniMax H3 di fal | Video 5 detik |
| 5. Reader | Creature | 2.200 pose acak dirender dengan joint diketahui; DINOv2 dilatih | `reader.pt` |
| 6. Read joints | Clip | Reader menemukan joint di kedua view setiap frame | `det.npz` |
| 7. Two views → 3D | Clip | Triangulasi dengan tinggi bersama | Joint 3D |
| 8. Fit rig | Clip | FK + IK + robust reprojection loss | `motion.json` → GLB |

Waktu dan biaya yang diklaim:

- dataset + training reader: sekitar 75 menit di RTX 4090; training sekitar 20 menit;
- membaca clip: sekitar 12 detik; fit: sekitar 45 detik;
- export GLB + render: sekitar 3 menit per clip;
- video 5 detik: sekitar $0.26;
- satu gerakan layak: sekitar $3 all-in, karena rata-rata butuh sekitar 7 clip;
- creature baru dengan 5 gerakan: sekitar $17.

### 6.3 Kontrak dua kamera

Ini bagian paling penting untuk Aetheria. Di `docs/PIPELINE.md`:

- layout 1280 × 720;
- front view di kiri: kamera ortografis di `-Y`, melihat ke `+Y`, menghadap wajah creature;
- side view di kanan: kamera ortografis di `-X`, melihat ke `+X`, menghadap flank kanan;
- kedua view berbagi sumbu vertikal: baris pixel yang sama = tinggi `z` yang sama;
- ground di baris `GROUND_V`;
- satu pixel = `M_PER_PX` meter di kedua view;
- front memberi `x`, side memberi `y`, tinggi bersama memberi `z`.

Kontrak ini menghilangkan ambiguitas skala dan baseline yang sering merusak visual hull. Sebelum implementasi `sheet_split`, Aetheria menormalisasi tinggi per crop dan memusatkan horizontal berdasarkan bounding box — bukan centerline tubuh. Sekarang `sheet_split` sudah menyediakan `centerlineXNorm`, `bodyHeightPx`, dan `footBaselineY`; kontrak anymove menunjukkan field tambahan yang masih berguna: **skala metrik eksplisit, mask path, dan source hash**.

### 6.4 Reader dan solver

Reader:

- backbone DINOv2 ViT-B/14 with registers (`facebook/dinov2-with-registers-base`, Apache-2.0);
- fine-tune end-to-end;
- tiap view di-pad ke 448 × 448;
- head konvolusi menghasilkan heatmap 128 × 128 per joint;
- target Gaussian sigma 2;
- peak di-refine sub-pixel;
- 4% sample di-hold out.

Solver:

- forward kinematics Blender diimplementasikan ulang di torch;
- root bebas;
- Euler bone lain dibatasi dengan sigmoid;
- joint ditriangulasi: `x` dari front, `y` dari side, tinggi berbobot 0.25 front / 1 side;
- root rotation dari weighted Kabsch;
- analytic IK sebagai starting point;
- loss reprojeksi robust Cauchy, skala 40 px → 6 px pada 60% pertama dari 1.500 langkah Adam;
- ditambah acceleration, angular velocity, pull to rest, dan ground term;
- contact detection untuk kaki yang menapak.

### 6.5 Gate kualitas

`tools/score_takes.py` memakai:

| Gate | Ambang | Arti |
|---|---|---|
| `paw` | ≥ 0.8 | Tinggi kaki di kedua view sepakat |
| `front_x` | ≤ 3 px | Rig jatuh di bacaan front |
| `side` | ≤ 8.5 px | Rig jatuh di bacaan side |
| confidence | > 0.3 | Hanya bacaan yakin yang dihitung |

Gate ini adalah **shortlist**, bukan jaminan. Pada run yang membuat sembilan creature, 58% clip lulus (193 dari 335), dan sebagian yang lulus masih terlihat salah. Karena itu `showcase.mp4` tetap harus ditonton.

### 6.6 Kebutuhan

- NVIDIA GPU CUDA, 12 GB untuk training reader, 24 GB lebih aman;
- Blender 5.x;
- Python 3.11;
- kunci fal untuk video generation;
- Windows lewat Git Bash;
- tidak ada versi cloud resmi.

Tanpa GPU, hanya sebagian pipeline yang bisa dicoba (misalnya fit contoh dragon di CPU), tetapi tidak bisa membuat reader baru.

### 6.7 Batas yang diakui

- **Eight-legged walking** tidak bagus; dua view tidak sepakat soal kaki mana yang naik.
- **Lying down** tidak didukung; reader dilatih dari pose acak dalam limit, bukan berbaring.
- **Bird wings** tidak cocok; eagle dikeluarkan.
- **Tail swipes** sering gagal; T-rex tail drop setelah enam percobaan.
- **Foot slide** 1–2 cm per langkah; belum ada foot pinning.
- **Fast runs** terlihat seperti fast walk.
- **Retarget ke creature lain** tidak didukung; animasi hanya cocok untuk creature yang dibuat reader-nya.
- **File berat:** 55.000–60.000 triangle + tekstur 4K, tanpa LOD ringan.
- **Skeleton ditempatkan manual.**
- **Video model bisa drift**; warna limb bisa tertukar.
- **Overhead moves** bisa keluar frame.
- **Fur/cloth** butuh bone tambahan.

### 6.8 Lisensi

- Kode repo: Apache-2.0.
- Nama/mark Patch tidak termasuk.
- DINOv2: Apache-2.0.
- MiniMax H3: community license; hosted fal tunduk pada terms fal.
- Tripo/FLUX: terms masing-masing.
- Output yang dihasilkan tidak otomatis mendapat lisensi Apache-2.0; tergantung model dan kunci yang dipakai.
- LoRA wolf di release adalah LoRA pada MiniMax H3, sehingga tunduk pada lisensi MiniMax, bukan Apache-2.0.

### 6.9 Relevansi untuk Aetheria

**Yang bisa diadopsi, dengan tautan ke kode:**

1. **Kontrak dua-view metrik** — definisi layout [`mocap/layout.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/mocap/layout.py), deteksi joint [`mocap/detect.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/mocap/detect.py), solver triangulasi/fit [`mocap/solve.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/mocap/solve.py). Relevan untuk `sheet_split`/`visual_hull`: baseline, skala, dan sumbu eksplisit.
2. **Reader dan dataset terpisah** — model [`mocap/model.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/mocap/model.py), trainer [`mocap/train.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/mocap/train.py), generator dataset/render Blender [`blender/render_dataset.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/blender/render_dataset.py) — arsitektur modular, bukan dependency yang disalin.
3. **Gate kualitas dan pack** — scorer [`tools/score_takes.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/tools/score_takes.py), capture [`tools/capture.sh`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/tools/capture.sh), pack [`tools/pack.sh`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/tools/pack.sh) dan [`blender/pack_glb.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/blender/pack_glb.py).
4. **Rig prep/apply motion** — [`blender/build_rig.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/blender/build_rig.py) dan [`blender/apply_motion.py`](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/blender/apply_motion.py) berguna untuk mempelajari struktur bridge Blender, tapi bukan auto-rig Aetheria.
5. **Pola “pass adalah shortlist, bukan yes”** — metrik dari scorer harus disertai showcase visual.

**Yang tidak cocok sebagai fitur inti Aetheria sekarang:**

**Yang tidak cocok sebagai fitur inti Aetheria sekarang:**

- Per-creature reader training: mahal, butuh GPU, dan tidak generalisasi.
- Video-to-motion untuk humanoid: butuh rig 3D dan video; bukan solusi sheet.
- Retarget ke karakter lain: anymove sendiri menyatakan tidak mendukung.
- Mesh 55–60k triangle + 4K texture: berat untuk runtime browser.

---

## 7. Sintesis: posisi ketiganya di pipeline Aetheria

### 7.1 Lapisan yang berbeda

```text
Referensi / sheet
      │
      ├─ reference-to-game ──► kontrak aset, bukti, pemilihan representasi
      │
      ├─ klad ───────────────► authoring 2D, parts, bones, weights, clips
      │
      └─ Aetheria ───────────► sheet_split → cutout 2.5D / visual hull / image-to-3D
                                      │
                                      ├─ cutout_bind ──► 2.5D multi-view
                                      └─ rig 3D ──────► GLB/VRM
                                                            │
                                                            └─ anymove ──► motion capture non-human
```

### 7.2 Tiga jalur untuk sheet pengguna

| Jalur | repos yang relevan | Bentuk | Gerak | Batas |
|---|---|---|---|---|
| **A. 2.5D cutout** | klad (konsep), reference-to-game (kontrak) | Bagian tubuh 2D berlapis + bone; `CutoutViewsSpec` sudah 5 view | Ya, view terbatas | Bukan 360°; butuh pemisahan bagian |
| **B. Visual hull + rig** | reference-to-game (manifest), anymove (QA) | Mesh 3D statis → `auto_rig_hull` 19-bone atau rig manual/UniRig | Ya, setelah rig | Mesh kasar; rig 19-bone belum produksi penuh |
| **C. Image-to-3D + rig** | reference-to-game (manifest) | Mesh dari sidecar → rig | Ya, setelah rig | Butuh service/GPU; lisensi model |

`anymove` tidak masuk jalur A/B/C sebagai pengganti; ia hanya relevan **setelah** ada creature 3D ber-rig dan targetnya gerak non-human.

### 7.3 Yang tidak diselesaikan ketiganya

- Memisahkan bagian tubuh secara semantik.
- Menjamin tekstur sisi belakang yang tidak ada.
- Mengubah gambar menjadi mesh 3D tanpa service eksternal.
- Memberi rig produksi penuh (fingers, face, twist bones) dari mesh mentah.

Aetheria sudah menutup sebagian gap sebelumnya: `sheet_split`, centerline alignment, `autoMirror`, `evaluate_visual_hull_view_iou`, `auto_rig_hull`, dan `CutoutViewsSpec.three_quarter_back` sudah ada di `b0234d1`. Yang masih terbuka adalah **authoring parts 2.5D, manifest/bukti aset, QA gerak, dan pipeline video-to-motion** — bukan lagi sekadar “tidak ada auto-rig”.

---

## 8. Gap dan rekomendasi untuk Aetheria

### 8.1 P0 — Kontrak aset dan bukti

**Masalah:** aset dan klaim rig/animasi saat ini tersebar; tidak ada manifest yang mengikat sumber, representasi, status, dan bukti.

**Adopsi dari reference-to-game:**

- `assets.json`-style manifest dengan field:
  - `id`, `identity`, `referenceIds`;
  - `representation` (`sprite`, `cutout`, `mesh`, `hybrid`);
  - `requiredViews`/`requiredStates`;
  - `pivots`, `sockets`, `collisionRole`;
  - `qualityConstraints`;
  - `status` (`planned`, `generated`, `accepted`, `rejected`, `deferred`);
  - `runtimePath`, `provenance`, `license`.
- `review.json`-style review dengan cek terpisah: style, geometry, rig, animation, runtime, license.
- Fingerprint sumber dan bukti ber-hash.
- Aturan: aset `accepted` wajib punya runtime path dan bukti yang masih segar.

**Acceptance:**

- Semua aset karakter punya manifest.
- Tidak ada aset `accepted` tanpa provenance.
- Perubahan sumber membatalkan review lama.
- `validate` menolak manifest tidak lengkap.

### 8.2 P0 — Validasi metrik alignment dua-view

**Status Aetheria:** `sheet_split` sudah menghasilkan `views/*.png` dan `views.json` dengan schema `aetheria.sheet_split.v1`. Manifest itu sudah memuat `angleDeg`, `pitchDeg`, `bodyHeightPx`, `footBaselineY`, `centerlineXNorm`, `maxBodyHeightVariancePct`, dan `maxBaselineDriftPx`. `visual_hull` sudah menerima `manifestPath`, memakai centerline, dan mendukung `autoMirror` serta `silhouetteQa`.

**Yang masih kurang dibanding kontrak anymove:**

- `pixelsPerMeter` eksplisit di manifest, bukan hanya tinggi pixel.
- `sourceHash` untuk mengikat view ke sheet asal.
- `maskPath`/alpha terpisah, agar konsumen tidak perlu menebak dari RGBA.
- `ortho` dan konvensi sumbu yang eksplisit.
- Validasi otomatis bahwa `bodyHeightPx`, `footBaselineY`, dan `centerlineXNorm` berada dalam toleransi sebelum hull dijalankan.

**Adopsi dari anymove:**

- Tambahkan metrik `pixelsPerMeter`, `sourceHash`, `maskPath`, dan konvensi kamera/sumbu ke schema `views.json` (schema baru yang tetap membaca versi lama).
- Gunakan aturan “baris pixel yang sama = tinggi yang sama” untuk semua view.
- Tolak manifest yang baseline/centerline-nya di luar toleransi.
- Simpan `silhouetteQa` bersama output hull.

Kode rujukan: [layout kontrak dua kamera](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/mocap/layout.py), [solver dan fit](https://github.com/patch-gg/anymove/blob/8b42c4818ea702de90edd7f2cb22195b6a34dbf0/mocap/solve.py), serta implementasi Aetheria yang sudah ada: [`sheet_split.rs`](../../core/aetheria-rig/src/sheet_split.rs), [`visual_hull.rs`](../../core/aetheria-rig/src/visual_hull.rs), [`SheetSplitManifest`](../../core/aetheria-rig/src/sheet_split.rs#L78-L91).

**Acceptance:**

- Variasi tinggi tubuh < 1%.
- Baseline kaki < 1 px.
- Centerline konsisten; prop asimetris tidak menggeser torso.
- `visual_hull` menerima 5–8 view tanpa pergeseran.
- `silhouetteQa.meanSilhouetteIou` dan `minSilhouetteIou` tercatat.

### 8.3 P1 — Model part/rig 2.5D

**Masalah:** `cutout_slice` hanya memisahkan komponen terhubung; `CutoutPartSpec` sudah punya target/pivot/skin_bones, dan `CutoutViewsSpec` sekarang punya lima slot termasuk `three_quarter_back`. Yang belum ada adalah alur authoring parts yang deterministik: menamai bagian, menetapkan pivot, mengikat ke bone, dan menyimpan pose/clip sebagai data.

**Adopsi dari klad:**

- Part ID stabil dan hierarki part.
- Pivot dan bone binding eksplisit.
- Weight per bagian.
- Pose/key per frame.
- Clip bernama dan timing.
- Edit batch JSON (opsional).

**Jangan menyalin aplikasi klad.** Implementasi schema dan editor Aetheria sendiri; gunakan `docs/format.md` MIT hanya sebagai referensi interop jika perlu.

**Acceptance:**

- Satu karakter 2.5D bisa dirakit dari parts.
- View front/3-4/side/3-4-back/back memakai part yang sama.
- Pose dasar (angkat tangan, tekuk lutut) tidak merusak gambar.
- Ekspresi bisa diganti sebagai skin/texture swap.

### 8.4 P1 — Gate QA gerak

**Adopsi dari anymove:**

- Ukur reprojeksi/landmark, bukan hanya render.
- Gate terpisah: view agreement, foot contact, root motion, loop seam.
- Pass = shortlist; review visual tetap wajib.
- Simpan `showcase`/strip untuk audit.

**Acceptance:**

- Clip baru punya metrik.
- Clip di bawah ambang tidak masuk pustaka.
- Review manusia tercatat.

### 8.5 P2 — Job ledger generasi berbayar

Jika Aetheria memakai sidecar image-to-3D/video berbayar:

- catat intent sebelum request;
- simpan request ID dan status;
- deduplikasi job identik;
- jangan retry saat status ambigu;
- reservasi budget;
- catat model, prompt, seed, dan lisensi output.

Ini diadopsi dari pola fal adapter reference-to-game, bukan kodenya.

### 8.6 P3 — Video-to-motion sidecar

Riset terpisah, bukan fitur inti:

- hanya untuk creature non-human yang sudah ber-rig;
- butuh GPU dan video model;
- kualitas belum tentu cukup untuk produksi;
- lisensi output rumit.

Untuk karakter humanoid dari sheet, jalur ini tidak menyelesaikan masalah.

### 8.7 Yang sebaiknya tidak diadopsi

| Item | Alasan |
|---|---|
| Aplikasi klad | Lisensi source-available, batas omzet, larangan distribusi |
| Model/weights anymove | Lisensi MiniMax/Tripo/FLUX/fal; output tidak otomatis Apache |
| Generator game reference-to-game | Domain berbeda; Aetheria punya runtime |
| Per-creature DINOv2 reader | Mahal, butuh GPU, tidak generalisasi |
| Fal sebagai dependensi wajib | Aetheria harus tetap bisa berjalan lokal |
| Klaim bahwa auto-rig 19-bone setara rig produksi penuh | Belum ada finger/face/twist bones; perlu QA dan cleanup |

### 8.8 Ringkasan prioritas

| Prioritas | Pekerjaan | Ukuran | Risiko | Dependensi |
|---|---|---|---|---|
| P0 | Manifest aset + review | Kecil–sedang | Overhead dokumen | Tidak ada |
| P0 | `views.json` + validasi metrik alignment | Kecil–sedang | Schema lama harus tetap kompatibel | `sheet_split` |
| P1 | Schema part/rig 2.5D | Sedang | Kompleksitas editor | P0 alignment |
| P1 | Gate QA gerak | Kecil–sedang | Metrik tidak menangkap semua | Rig/animasi |
| P2 | Job ledger | Kecil | Hanya relevan jika berbayar | Sidecar |
| P3 | Video mocap | Besar | GPU, lisensi, kualitas | Rig 3D |

---

## 9. QA dan acceptance jika diadaptasi

### 9.1 Aset

- Manifest lengkap: identitas, sumber, representasi, status, runtime path.
- Provenance: model, prompt, seed, operator, tanggal.
- Lisensi: kode, model, dan output dipisahkan.
- Review: cek terpisah, bukti ber-hash, masih segar.
- Tidak ada aset `accepted` tanpa bukti.

### 9.2 Alignment

- Tinggi tubuh konsisten.
- Baseline kaki konsisten.
- Centerline tubuh konsisten.
- Tidak ada background/bayangan/label.
- Prop terpisah dari body.
- Sudut view tercatat.
- `views.json` schema `aetheria.sheet_split.v1` valid; `maxBodyHeightVariancePct` dan `maxBaselineDriftPx` dalam ambang.
- `silhouetteQa` hull tercatat dan tidak di bawah ambang proyek.

### 9.3 Rig 3D

- Skeleton minimal 19 joint VRM-named (`hips`..`rightFoot`) untuk `auto_rig_hull`; rig produksi penuh butuh finger/face/twist tambahan.
- Weight normalized, maksimal 4 influence, `maxWeightSumErr` mendekati 0.
- Tidak ada vertex tanpa weight.
- Deformasi dasar lulus.
- Foot contact tidak melayang.
- Retarget clip berjalan.

### 9.4 Motion

- Reprojection error di bawah ambang.
- View agreement di atas ambang.
- Foot slide terukur.
- Loop seam halus.
- Root motion benar.
- Review visual tercatat.

### 9.5 Runtime

- GLB/VRM valid.
- Ukuran file sesuai target.
- FPS sesuai target.
- Tidak ada dependensi eksternal yang tidak terdokumentasi.

---

## 10. Risiko dan keputusan terbuka

### 10.1 Risiko

| Risiko | Dampak | Mitigasi |
|---|---|---|
| Lisensi klad disalahpahami | Distribusi ilegal | Pisahkan aplikasi vs format MIT; review hukum |
| Lisensi model anymove | Output tidak boleh dipakai bebas | Catat model, provider, terms |
| Klaim kualitas dari README | Ekspektasi salah | Benchmark lokal sebelum adopsi |
| GPU/kosten anymove | Tidak scalable | Sidecar opsional, bukan fitur inti |
| Per-creature reader | Mahal dan tidak umum | Jangan jadikan fitur default |
| Sheet bukan T-pose | Rigging sulit | T-pose sheet atau cleanup |
| View tidak konsisten | Hull gepeng | Kontrak `views.json` |
| Auto-rig buruk | Deformasi rusak | QA + cleanup manual |
| Agent skill berbahaya | Prompt injection / akses file | Sandbox, izin eksplisit, review |
| Job berbayar ambigu | Double charge | Ledger + no blind retry |

### 10.2 Keputusan terbuka

1. Target utama: 2.5D cutout atau 3D rigged?
2. Apakah Aetheria perlu impor `.klad`, atau cukup meniru konsepnya?
3. Apakah akan memakai sidecar image-to-3D berbayar?
4. Apakah akan membangun video-to-motion untuk creature?
5. Siapa yang memiliki review akhir aset: agent, artis, atau keduanya?
6. Apakah manifest aset masuk ke `docs/` saja atau menjadi schema runtime?
7. Apakah perlu dukungan `.klad` sebagai format interop resmi?

### 10.3 Rekomendasi keputusan

- **Ya** untuk manifest aset dan review sebelum menambah fitur rig.
- **Ya** untuk `views.json` sebelum menjalankan visual hull pada sheet nyata.
- **Ya** untuk gate QA gerak sebelum mengklaim animasi “siap”.
- **Tidak** untuk memasukkan klad ke distribusi Aetheria.
- **Tidak** untuk menjadikan anymove fitur inti sekarang.
- **Tidak** untuk mengklaim sheet → 3D otomatis tanpa rigging.

---

## 11. Referensi

### 11.1 Repo eksternal

| Repo | Commit | Tanggal | Lisensi | Link |
|---|---|---|---|---|
| reference-to-game | `6a00e491f578bbfcbdba45f0c7bddf4693016e61` | 2026-11-22 | MIT | https://github.com/gokayfem/reference-to-game |
| klad | `240f627ca11ff5022a3c0b6bf5281350567182ab` | 2026-11-29 | PolyForm Internal Use 1.0.0 | https://github.com/klad-app/klad |
| anymove | `8b42c4818ea702de90edd7f2cb22195b6a34dbf0` | 2026-11-12 | Apache-2.0 | https://github.com/patch-gg/anymove |

### 11.2 Dokumen yang dibaca

**reference-to-game:**

- `README.md`
- `docs/SCOPE.md`
- `docs/EVIDENCE.md`
- `skills/reference-to-game/SKILL.md`
- `skills/reference-to-game/references/asset-production.md`
- `skills/reference-to-game/references/case-lessons.md`
- `skills/reference-to-game/references/cli.md`
- `LICENSE`

**klad:**

- `README.md`
- `LICENSE`, `LICENSE-MIT`
- `docs/format.md`
- `docs/cli.md`
- `docs/guide/bones.md`
- `docs/guide/animating.md`
- `docs/guide/exporting.md`
- `docs/skill/SKILL.md`
- `docs/skill/drawing/SKILL.md`

**anymove:**

- `README.md`
- `docs/PIPELINE.md`
- `docs/PACKS.md`
- `skills/anymove/SKILL.md`
- `requirements.txt`
- `LICENSE`

### 11.3 Kode Aetheria yang dibandingkan

- [`sheet_split.rs`](../../core/aetheria-rig/src/sheet_split.rs) — pemisah sheet, alignment baseline/centerline, dan `views.json`.
- [`visual_hull.rs`](../../core/aetheria-rig/src/visual_hull.rs) — auto-mirror dan silhouette IoU QA.
- [`auto_rig_hull.rs`](../../core/aetheria-rig/src/auto_rig_hull.rs) — auto-rig humanoid 19 joint dan skin weights.
- [`cutout_rig.rs`](../../core/aetheria-rig/src/cutout_rig.rs) — binding parts dan lima slot view.
- [`rig_studio.rs`](../../core/aetheria-engine/src/tool/rig_studio.rs) — action `sheet_split`, `visual_hull`, `auto_rig_hull`, `cutout_bind`.

### 11.4 Dokumen Aetheria

- [`CHARACTER-SHEET-TO-ANIMATABLE-3D.md`](../../architecture/raster-360/CHARACTER-SHEET-TO-ANIMATABLE-3D.md) — analisis sheet → 3D, tiga jalur, gap.
- [`CHARACTER-SHEET-IMPLEMENTATION-REPORT.md`](../../architecture/raster-360/CHARACTER-SHEET-IMPLEMENTATION-REPORT.md) — hasil implementasi P0–P3 dan E2E.
- [`RASTER-TO-360-RESEARCH.md`](../../architecture/raster-360/RASTER-TO-360-RESEARCH.md) — riset raster → 360°.
- [`RASTER-TO-360-IMPLEMENTATION-REPORT.md`](../../architecture/raster-360/RASTER-TO-360-IMPLEMENTATION-REPORT.md) — implementasi F0–F3.
- [`SPINE-RUNTIMES-MOTION-ADOPTION.md`](../spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md) — playback dan `AnimationState`.
- [`README.md` gerak](../../architecture/gerak/README.md) — roadmap gerak.
- [`UNIVERSAL-MOTION-SPEC.md`](../../architecture/gerak/UNIVERSAL-MOTION-SPEC.md) — kontrak Universal Motion.

### 11.5 Lisensi pihak ketiga yang disebut

- DINOv2: Apache-2.0.
- MiniMax H3: community license.
- Tripo, FLUX, fal: terms masing-masing.
- PolyForm Internal Use 1.0.0: https://polyformproject.org/licenses/internal-use/1.0.0

---

## 12. Lampiran

### 12.1 Checklist audit

- [ ] Baca README dan dokumen scope.
- [ ] Cek lisensi kode, model, dan output.
- [ ] Cek apakah repo benar-benar melakukan yang diklaim.
- [ ] Cek batas yang diakui.
- [ ] Cek biaya dan hardware.
- [ ] Cek apakah ada benchmark independen.
- [ ] Catat commit yang diaudit.
- [ ] Jangan mengklaim kualitas tanpa uji lokal.

### 12.2 Contoh manifest aset

```json
{
  "id": "farmer_body",
  "identity": "Farmer",
  "referenceIds": ["sheet_front", "sheet_side"],
  "representation": "mesh",
  "requiredViews": ["front", "three_quarter_front", "side", "three_quarter_back", "back"],
  "pivots": { "feet": [0, 0, 0] },
  "sockets": { "basket": "hand_r" },
  "collisionRole": "character",
  "qualityConstraints": {
    "maxTriangles": 100000,
    "watertight": true,
    "textureMax": 2048
  },
  "status": "generated",
  "runtimePath": "characters/farmer/farmer.glb",
  "provenance": {
    "method": "visual_hull",
    "sourceHash": "sha256:...",
    "operator": "artist"
  },
  "license": "internal"
}
```

### 12.3 Contoh `views.json`

```json
{
  "character": "farmer",
  "canvas": [2048, 2048],
  "pixelsPerMeter": 640,
  "groundY": 1180,
  "centerlineX": 1024,
  "bodyHeightPx": 1024,
  "views": [
    { "name": "front", "yawDeg": 0, "image": "views/front.png", "mask": "masks/front.png" },
    { "name": "three_quarter_front", "yawDeg": 45, "image": "views/three_quarter_front.png", "mask": "masks/three_quarter_front.png" },
    { "name": "side", "yawDeg": 90, "image": "views/side.png", "mask": "masks/side.png" },
    { "name": "three_quarter_back", "yawDeg": 135, "image": "views/three_quarter_back.png", "mask": "masks/three_quarter_back.png" },
    { "name": "back", "yawDeg": 180, "image": "views/back.png", "mask": "masks/back.png" }
  ]
}
```

### 12.4 Peta bukti

| Klaim | Sumber |
|---|---|
| reference-to-game MIT | `LICENSE` repo |
| reference-to-game tidak punya evaluasi terkontrol | `docs/EVIDENCE.md` |
| Sheet penuh tidak cocok untuk endpoint single-object | `skills/reference-to-game/SKILL.md` |
| Mesh statis tidak otomatis punya rig | `references/asset-production.md` |
| klad format `klad/9` | `docs/format.md` |
| klad aplikasi PolyForm, format MIT | `LICENSE`, `LICENSE-MIT` |
| klad bones masih preview | `README.md`, `docs/guide/bones.md` |
| anymove butuh GPU, Blender, fal | `README.md`, `skills/anymove/SKILL.md` |
| anymove memakai dua kamera dan DINOv2 | `docs/PIPELINE.md` |
| anymove gate kualitas | `docs/PACKS.md` |
| anymove 58% clip lulus | `README.md`, `docs/PACKS.md` |
| anymove Apache-2.0, model lain | `LICENSE`, `README.md` |

### 12.5 Glosarium

- **Agent skill:** instruksi terstruktur yang dibaca agent untuk menjalankan workflow.
- **Cutout:** gambar 2D berlapis yang digerakkan bone.
- **DINOv2:** backbone vision transformer untuk membaca joint.
- **fal:** platform inferensi model berbayar.
- **FK:** forward kinematics; posisi joint dari rotasi bone.
- **IK:** inverse kinematics; rotasi bone dari target posisi.
- **Kabsch:** algoritma mencari rotasi terbaik antara dua set titik.
- **Provenance:** catatan asal-usul aset.
- **Reprojection:** proyeksi joint 3D kembali ke view 2D untuk diukur errornya.
- **Root motion:** gerak akar skeleton yang memindahkan karakter.
- **Two-view contract:** aturan kamera dan skala yang membuat dua view bisa ditriangulasi.

---

**Akhir laporan.** Dokumen ini adalah audit konseptual. Tidak ada repo eksternal yang dijalankan, tidak ada model yang dipanggil, dan tidak ada kode Aetheria yang diubah.
