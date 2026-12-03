# Audit `spine-animation-ai`: bagian yang berguna untuk Aetheria

> **Status:** audit konseptual, bukan adopsi kode. Repo tidak di-clone atau dijalankan.
>
> **Baseline repo:** `GenielabsOpenSource/spine-animation-ai`, commit `702b71689cac826efee942ee4564fef9560d6ef8` (2026-08-26).
>
> **Baseline Aetheria:** commit `9efed97` (`feat(rig): complete Spine adoption P1-P3 (inverse clipping, PathChain constraint, feature-flagged JSON importer)`, 2026-12-03).
>
> **Catatan lisensi:** repo menggunakan PolyForm Noncommercial 1.0.0. **Jangan vendoring, redistribusi, atau penggunaan komersial** berdasarkan lisensi ini; dapatkan izin komersial tertulis dari pemilik. Spine Editor/Runtime/format juga memiliki ketentuan lisensi Esoteric Software tersendiri.

---

## 1. Ringkasan

Repo ini adalah **skill/co-pilot untuk membuat animasi 2D skeletal Spine**, bukan pengganti Spine dan bukan image-to-3D. Untuk sheet karakter Aetheria, ide yang paling relevan adalah:

1. **Posisikan part PNG terhadap gambar karakter utuh** memakai SIFT + RANSAC; fallback template matching untuk part kecil.
2. **Perkirakan draw order** dari overlap antarpart.
3. **Simpan koreksi sebagai delta yang bisa ditinjau/revert**, bukan menulis ulang data tanpa riwayat.
4. **Bangun data skeleton/atlas dan preview interaktif** sebagai pipeline authoring 2D.
5. **Pisahkan rekonstruksi part dari binding/animasi**. Repo sendiri mengasumsikan part sudah dipisah atau meminta Gemini menghasilkan ulang sprite atlas.

Kecocokan dengan Aetheria: **tinggi untuk 2.5D cutout authoring**, **rendah untuk 3D mesh/rig**, dan **tidak cocok untuk penggunaan kode langsung karena PolyForm Noncommercial**.

### Keputusan singkat

| Pertanyaan | Jawaban |
|---|---|
| Bisa membantu sheet jadi karakter bergerak? | Ya, sebagai referensi workflow untuk 2D skeletal animation. |
| Membuat 3D mesh? | Tidak. Output utamanya Spine JSON + atlas + HTML preview. |
| Membuat bagian tubuh dari sheet otomatis? | Ada jalur Gemini `split_character.py`, tetapi hasil generatif dan connected-components; bukan segmentasi semantik deterministik. |
| Bisa dipakai langsung di produk komersial? | Tidak berdasarkan PolyForm Noncommercial 1.0.0. Perlu lisensi komersial terpisah. |
| Apa yang layak dibawa ke Aetheria? | Konsep alignment part, occlusion ordering, reversible corrections, preview loop, bukan kode. |

---

## 2. Apa yang dilakukan repo

README mendeskripsikan Claude skill yang membantu:

- memecah satu gambar karakter menjadi sprite atlas part (opsional, lewat Gemini);
- mencari posisi part di gambar karakter yang sudah tersusun;
- menulis Spine skeleton JSON dan draw order;
- membuat preset animasi `idle`, `walk`, `run`, `attack`, `wave`, `jump`;
- membuat texture atlas;
- membuat preview HTML5 melalui **official Spine Web Player**;
- melakukan reskin karakter Spine yang sudah rigged melalui Reskin Studio.

Alur manual yang dipublikasikan:

```text
karakter utuh + PNG per part
  → position_parts.py (SIFT/RANSAC + fallback template match + occlusion order)
  → build_spine_json.py (bones, slots, attachments, animations)
  → make_atlas.py
  → generate_spine_player.py
  → preview di official Spine Web Player
```

Jalur dari satu gambar:

```text
karakter utuh
  → split_character.py: Gemini membuat atlas part baru
  → OpenCV connected components memotong komponen
  → posisi + skeleton + atlas + preview
```

Jalur split ini **menghasilkan ulang bentuk bagian tubuh memakai Gemini**. Itu berpotensi mengubah detail/proporsi; bukan pemisahan piksel asli yang bisa dianggap faithful. `connectedComponents` hanya memisahkan wilayah yang terputus, bukan mengenali kepala/lengan/kaki secara semantik.

---

## 3. Bagian kode yang berguna sebagai referensi

Semua link menuju commit audit yang tetap:

| Bagian | Kode/dokumen | Ide yang bisa dipelajari | Batas |
|---|---|---|---|
| Part positioning | [`scripts/position_parts.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/scripts/position_parts.py) | SIFT + FLANN + Lowe ratio + `estimateAffinePartial2D`/RANSAC; fallback multi-scale template matching | Gagal pada part tanpa tekstur khas, ilustrasi sangat simetris, atau part yang tak cocok dengan referensi |
| Occlusion/draw order | [`scripts/position_parts.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/scripts/position_parts.py) | Bangun relasi front/back dari overlap, lalu topological sort | Ambigu bila overlap kecil, warna sama, atau siklus occlusion |
| Split atlas generatif | [`scripts/split_character.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/scripts/split_character.py) | Contoh pipeline generate → mask → crop, dengan parameter dan debug yang eksplisit | Memanggil Gemini; mengubah artwork; connected-components bukan semantic segmentation |
| Skeleton & preset | [`scripts/build_spine_json.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/scripts/build_spine_json.py) | Authoring shorthand, generasi preset, konversi data animasi ke format Spine 4.2 | Output Spine-specific; wajib review format dan lisensi Spine |
| Atlas | [`scripts/make_atlas.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/scripts/make_atlas.py) | Packing sederhana dengan padding dan metadata region | Bukan packer produksi umum; row-based packing tidak optimal |
| Preview | [`scripts/generate_spine_player.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/scripts/generate_spine_player.py) | Preview mandiri untuk skeleton/atlas dan pilihan animasi/skin | Memuat official Spine Web Player dari CDN UNPKG; bukan runtime mandiri/offline sepenuhnya |
| Koreksi yang dapat diaudit | [`docs/adjustment-format.md`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/docs/adjustment-format.md) | Catat `original_offset`, delta user, dan `final_offset`; perubahan reversible | Format ini contoh dokumentasi, bukan bukti seluruh operasi pipeline memiliki undo/history |
| Struktur format Spine | [`references/spine-json-spec.md`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/references/spine-json-spec.md) | Checklist field, draw order, timeline, bezier | Quick reference pihak ketiga; validasi dengan dokumentasi resmi Spine |
| Reskin | [`reskin-app/app/backend/reskin/pipeline.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/reskin-app/app/backend/reskin/pipeline.py), [`atlas_rebake.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/reskin-app/app/backend/reskin/atlas_rebake.py) | Snapshot/composite → image edit → rebake ke region atlas | AI image editing bisa mengubah boundary/warna; perlu segment verification dan review manual |
| Parser/skin I/O | [`parser.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/reskin-app/app/backend/spine/parser.py), [`skin_writer.py`](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/reskin-app/app/backend/spine/skin_writer.py) | Contoh baca/tulis proyek Spine untuk fitur reskin | Jangan diperlakukan sebagai parser/runtime lengkap atau siap production tanpa audit |

---

## 4. Apa yang bisa dipakai Aetheria

### 4.1 `cutout_bind` workflow: posisi part + draw order

Aetheria sudah punya `sheet_split`, `cutout_slice`, `cutout_bind`, lima slot view, bone binding, `partTree`, `skins`, dan runtime rig 2.5D. Konsep `position_parts.py` cocok sebagai **alat bantu authoring opsional** setelah part PNG tersedia:

1. Pilih satu view sebagai assembled reference (mis. front).
2. Untuk setiap part PNG, estimasi `x`, `y`, `scale`, `rotation` dan confidence.
3. Gunakan overlap untuk menyarankan urutan belakang→depan.
4. Tampilkan overlay debug dan minta persetujuan/artis untuk part ambigu.
5. Simpan hasil sebagai binding proposal, jangan langsung overwrite `cutout-rig.json`.
6. Ulangi per-view; jangan menganggap transform front otomatis benar untuk side/back.

**Batas penting:** sheet karakter user tidak berisi potongan tubuh. Repo ini pun tidak menyelesaikan segmentasi faithful secara otomatis; jalur Gemini menggambar ulang part. Prioritas aman untuk Aetheria tetap manual/SAM segmentation dengan sumber asli dan mask review.

### 4.2 Reversible correction ledger

Format koreksinya memberi pola sederhana untuk operasi authoring:

```json
{
  "partId": "forearm_r",
  "source": { "pivot": [0.42, 0.18], "offset": [12, -6], "rotationDeg": 0 },
  "delta": { "offset": [3, -2], "rotationDeg": 4 },
  "result": { "offset": [15, -8], "rotationDeg": 4 },
  "review": { "status": "accepted", "evidence": "review/front-overlay.png" }
}
```

Ini **pola usulan**, bukan schema Aetheria yang sudah ada. Cocok untuk mencatat koreksi pivot/offset/draw order agar dapat direview, dibatalkan, dan dibandingkan antariterasi.

### 4.3 Preview loop dan Spine JSON

Repo berguna jika Aetheria ingin **mengevaluasi impor/export Spine JSON**. Tetapi Aetheria sudah memilih clean-room motion concepts dan memiliki runtime sendiri. Hindari mengubah generator ini menjadi jalur default karena:

- output mengikat ke schema Spine 4.2;
- preview menggunakan official Spine Web Player;
- lisensi repo noncommercial;
- format Spine dan runtime resmi memiliki syarat lisensi terpisah.

### 4.4 Reskin: berguna sebagai konsep, bukan jalur otomatis aman

`reskin-app` menunjukkan cara mempertahankan geometri rig yang ada sambil mengedit texture atlas dan memetakan ulang region. Ini lebih relevan untuk variasi kostum/warna setelah karakter sudah rigged daripada membuat rig dari sheet. Risiko utamanya: image model dapat mengubah tepi part, detail, atau ukuran atlas sehingga rebake salah.

---

## 5. Cocokkan dengan Aetheria

| Fitur repo | Kemampuan Aetheria sekarang | Keputusan |
|---|---|---|
| Split satu gambar menjadi part | `cutout_slice` connected-component; `sheet_split` untuk view | Jangan adopsi split generatif; pertimbangkan semantic segmentation dengan preview mask |
| Position parts di assembled reference | Belum ada solver SIFT/RANSAC khusus cutout | Spike kecil opsional setelah input part terpisah tersedia |
| Draw-order inference | `z_order`/part tree tersedia, tetapi perlu authoring | Adopsi sebagai saran + confidence, bukan auto-commit |
| Generate Spine JSON | Aetheria punya rig, clips, renderer sendiri | Jangan menjadikan Spine JSON runtime default |
| Spine Web Player preview | Aetheria punya preview/rig studio | Tidak perlu dependency CDN; bisa jadi referensi UI/debug |
| Reversible offsets | Belum ada format umum untuk koreksi part | Berguna sebagai manifest edit kecil, jika workflow authoring memerlukan audit |
| Auto-rig 2D | `cutout_bind` mengikat part ke bone yang dipilih | Repo memberi co-pilot dan estimasi, bukan semantic rigging penuh |
| Auto-rig 3D | Aetheria `auto_rig_hull` membangun 19 joint humanoid | Repo ini tidak memberi nilai untuk mesh 3D |

### 5.1 Spike yang paling kecil

Jika ingin menguji satu ide tanpa membawa dependency:

- input: satu assembled view + PNG part transparan;
- output: JSON kandidat transform dan draw order + overlay PNG;
- gunakan OpenCV feature match hanya sebagai kandidat; fallback manual bila confidence rendah;
- artis/agent harus meng-accept tiap transform;
- tes: fixture synthetic dengan transform diketahui, assert error posisi/skala/rotasi dan urutan occlusion.

Jangan mulai dari Gemini split atau animasi Spine JSON. Keduanya memperbesar scope dan menambah dependency/lisensi sebelum masalah posisi part terbukti.

---

## 6. Batas dan risiko teknis

1. **SIFT perlu fitur visual.** Bagian flat-color kecil, pola berulang, atau area tertutup bisa menghasilkan terlalu sedikit match.
2. **Transform terbatas.** `estimateAffinePartial2D` memodelkan translasi, skala uniform, dan rotasi; tidak mengatasi deformasi perspektif/non-rigid.
3. **Template fallback bisa salah lokasi.** Bagian yang tampak berulang (dua sepatu/lengan) dapat match ke sisi yang salah.
4. **Occlusion voting dapat berkonflik.** Hubungan overlap membentuk siklus; perlu deteksi cycle dan fallback manual.
5. **Split generatif bukan ekstraksi asli.** Gemini dapat mengubah wajah, warna, siluet, atau membuat bagian yang tak ada.
6. **Preset bukan motion capture.** Idle/walk/run adalah pola keyframe prosedural sederhana, bukan animasi yang dipelajari dari video.
7. **Preview bukan bukti runtime Aetheria.** Spine Web Player menunjukkan file Spine dapat dirender oleh runtime Spine, bukan bahwa Aetheria dapat memuat format itu.
8. **Tidak ada klaim benchmark.** Repo memuat contoh sombrero dan demo; ini bukan evaluasi independen lintas sheet.
9. **Lisensi komersial terblokir tanpa izin.** PolyForm Noncommercial melarang tujuan komersial; source repo tidak boleh masuk produk komersial berdasarkan lisensi saat ini.
10. **Aset pihak ketiga terpisah.** Model Gemini/Google, Spine runtime, fonts, contoh sprite, dan output memiliki terms masing-masing.

---

## 7. Lisensi

Repo menyatakan `PolyForm Noncommercial 1.0.0`:

- noncommercial use diizinkan sesuai ketentuannya;
- commercial purposes dikecualikan dari permitted purposes;
- repo meminta pihak komersial menghubungi Genielabs untuk lisensi terpisah;
- ini berbeda dari MIT/Apache-2.0;
- pemakaian Spine Web Player menambahkan syarat resmi Esoteric Software.

**Kesimpulan untuk Aetheria:** jangan copy/paste atau vendor kode repo ke Aetheria untuk distribusi/produk komersial. Konsep algoritma umum boleh dikaji secara terpisah, tetapi clean-room implementation, pencatatan sumber, dan review legal tetap perlu. Ini bukan nasihat hukum.

---

## 8. Rekomendasi

### Adopsi konseptual

- Reversible adjustment ledger untuk transform part.
- Estimasi part pose terhadap assembled view dengan confidence dan debug overlay.
- Occlusion graph untuk menyarankan draw order.
- Human approval untuk koreksi ambigu.
- Preview interaktif setelah perubahan rig.

### Jangan adopsi langsung

- `split_character.py` sebagai splitter utama: mengirim gambar ke Gemini dan menggambar ulang parts.
- `build_spine_json.py` sebagai format kanonik Aetheria.
- `generate_spine_player.py` atau Spine Web Player sebagai dependency runtime.
- `reskin-app` sebagai produk/fitur komersial tanpa lisensi terpisah.
- Kode repository apa pun sebelum lisensi penggunaan diselesaikan.

### Prioritas

| P | Tindakan | Hasil |
|---|---|---|
| P0 | Catat repo dan lisensi di index riset | Tidak hilang konteks legal |
| P1 | Prototype part-position suggestion pada input cutout terpisah | Mengurangi binding manual jika match cukup kuat |
| P1 | Preview overlay + confidence + correction history | Reviewable dan reversible |
| P2 | Pertimbangkan Spine JSON import hanya jika ada permintaan interoperabilitas konkret | Hindari format kedua tanpa kebutuhan |
| P3 | Reskin AI | Perlu terms, budget, provenance, dan atlas QA |

---

## 9. Referensi

### Repo audit

- [Repository](https://github.com/GenielabsOpenSource/spine-animation-ai)
- [README pada commit audit](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/README.md)
- [LICENSE: PolyForm Noncommercial 1.0.0](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/LICENSE)
- [SKILL.md](https://github.com/GenielabsOpenSource/spine-animation-ai/blob/702b71689cac826efee942ee4564fef9560d6ef8/SKILL.md)

### Aetheria

- [`CHARACTER-SHEET-TO-ANIMATABLE-3D.md`](../../architecture/raster-360/CHARACTER-SHEET-TO-ANIMATABLE-3D.md)
- [`CHARACTER-SHEET-IMPLEMENTATION-REPORT.md`](../../architecture/raster-360/CHARACTER-SHEET-IMPLEMENTATION-REPORT.md)
- [`sheet_split.rs`](../../../core/aetheria-rig/src/sheet_split.rs)
- [`cutout_rig.rs`](../../../core/aetheria-rig/src/cutout_rig.rs)
- [`auto_rig_hull.rs`](../../../core/aetheria-rig/src/auto_rig_hull.rs)
- [`SPINE-RUNTIMES-MOTION-ADOPTION.md`](../spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md)

---

**Akhir audit.** Ada konsep yang berguna untuk penempatan part dan review koreksi 2D. Tidak ada bukti bahwa repo menyelesaikan sheet → rig secara otomatis tanpa input bersih, dan lisensi noncommercial mencegah adopsi langsung ke distribusi komersial.
