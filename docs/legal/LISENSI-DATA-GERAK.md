# Lisensi Data Gerak (M0 — Gerbang L1, L2, L4, L5)

Dokumen ini mencatat verifikasi **teks lisensi sumber primer** (bukan ringkasan sekunder) untuk setiap kandidat sumber gerak pada Prompt 18 (`aetheria-rig`), beserta tanggal baca, URL langsung, dan hash SHA-256 sampel kecil sementara yang diaudit di luar repositori git.

> **Catatan non-penasihat hukum:** Catatan ini adalah rangkuman teknis dari teks publik sumber primer per tanggal baca, bukan nasihat hukum. Keputusan akhir pemakaian dan distribusi tetap berada pada owner proyek.

---

## Ringkasan Status Gerbang L1–L5 (2026-11-29)

| ID | Sumber | Status Primer (L1) | Lisensi Primer Terbaca | Wajib Atribusi (L3) | Pembatasan Utama | Status Unduhan M0 (L5) |
|---|---|---|---|---|---|---|
| **S1** | Quaternius Universal Animation Library (Standard) | **TERBACA** | **CC0 1.0 Universal** (pada halaman paket, OpenGameArt, dan berkas `License.txt` di dalam arsip); *catatan konflik situs umum QAL v1.0 di bawah* | Tidak diwajibkan oleh CC0 1.0 | Tidak ada pada CC0 1.0; *lihat catatan QAL v1.0 (2026-08-28) di situs utama Quaternius* | `14,541,205` byte (`13.87 MiB`, < 100 MB) di `%TEMP%` |
| **S2** | 100STYLE Dataset (Ian Mason et al.) | **TERBACA** | **CC BY 4.0 International** (Zenodo record `8127870` & halaman resmi penulis `ianxmason.com/100style/`) | **Ya** (wajib atribusi) | Wajib memberi kredit, tautan lisensi CC BY 4.0, dan indikasi perubahan bila dimodifikasi | 3 berkas individual total `11.04 MiB` (< 100 MB) di `%TEMP%`; arsip penuh `100STYLE.zip` (`1,400.49 MiB`) **tidak diunduh** (L5) |
| **S3** | CMU Graphics Lab Motion Capture Database + konversi BVH cgspeed (2010) | **TERBACA** (primer CMU); *situs cgspeed langsung tidak dapat dijangkau, verifikasi `READMEFIRST.txt` via mirror GitHub* | Ketentuan penggunaan langsung CMU (`mocap.cs.cmu.edu`) + pernyataan bebas-pembatasan-tambahan Bruce Hahne (`READMEFIRST.txt`) | **Diminta** (acknowledgment eksplisit CMU + nomor hibah NSF) | **Boleh** disertakan dalam produk yang dijual secara komersial; **dilarang menjual ulang data secara langsung walau sudah dikonversi** | 3 berkas individual total `4.79 MiB` (< 100 MB) di `%TEMP%` |
| **S4, S12** | VRoid VRMA, Mixamo | **TUNDA (L4)** | Tidak diaudit di M0 | — | Dilarang digunakan tanpa izin tertulis owner | Tidak diunduh |
| **S5, S7, S11** | LAFAN1, MoMask, AMASS/SMPL/HumanML3D | **HINDARI (L4)** | Non-komersial / ND / turunan AMASS | — | Dilarang keras masuk pipeline | Tidak diunduh |

---

## S1 — Quaternius Universal Animation Library (Standard)

* **Tanggal baca:** `2026-11-29`
* **URL primer yang dibaca:**
  1. Halaman rilis OpenGameArt: <https://opengameart.org/content/universal-animation-library>
  2. Halaman paket penulis: <https://quaternius.com/packs/universalanimationlibrary.html>
  3. Berkas lisensi di dalam arsip `universal_animation_librarystandard.zip`: `Animation Library[Standard]/License.txt`
  4. Teks hukum CC0 1.0 Universal: <https://creativecommons.org/publicdomain/zero/1.0/legalcode.txt>
  5. Halaman lisensi umum situs penulis (diperiksa untuk verifikasi konflik): <https://quaternius.com/license.html>

### Kutipan verbatim sumber primer

1. **Berkas `Animation Library[Standard]/License.txt` (di dalam arsip `universal_animation_librarystandard.zip`):**
   > ```text
   > License:
   > CC0 1.0 Universal (CC0 1.0)
   > Public Domain Dedication
   > https://creativecommons.org/publicdomain/zero/1.0/
   > ```

2. **Halaman OpenGameArt (`https://opengameart.org/content/universal-animation-library`):**
   > `License(s): CC0` (tautan mengarah ke `https://creativecommons.org/publicdomain/zero/1.0/`)
   > `This here is the Standard version which includes 45 of those animations.`

3. **Halaman paket Quaternius (`https://quaternius.com/packs/universalanimationlibrary.html`):**
   > `Formats FBX GLB Blend` · `License CC0` (tautan ke `https://creativecommons.org/publicdomain/zero/1.0/`)

4. **Teks hukum CC0 1.0 (`https://creativecommons.org/publicdomain/zero/1.0/legalcode.txt`):**
   > `Certain owners wish to permanently relinquish those rights to a Work for the purpose of contributing to a commons of creative, cultural and scientific works ("Commons") that the public can reliably and without fear of later claims of infringement build upon, modify, incorporate in other works, reuse and redistribute as freely as possible in any form whatsoever and for any purposes, including without limitation commercial purposes.`

5. **Temuan penting pada halaman lisensi global situs (`https://quaternius.com/license.html`, diperbarui `8/28/2026`):**
   > `Quaternius Asset License (QAL) v1.0 Last updated: 8/28/2026`
   > `You can use these assets, free of charge, in personal, educational, and commercial games and other projects, with no credit required. You just can't resell or redistribute the assets themselves as assets.`
   > `3. Restrictions You may not: a) Resell or redistribute the Assets themselves.`

* **Catatan kehati-hatian (L1/L2):** Arsip `universal_animation_librarystandard.zip` (April 2025) secara eksplisit menyertakan `License.txt` **CC0 1.0 Universal**, dan halaman paketnya sendiri masih menautkan ke `CC0 1.0`. Namun situs utama Quaternius telah menambahkan `QAL v1.0` pada `2026-08-28` untuk aset yang dirilis di bawah QAL. Bila kelak mengunduh ulang versi *Source* atau rilis baru dari `quaternius.com`, wajib memeriksa ulang `License.txt` di dalam arsipnya. Sesuai L2, arsip/aset mentah tetap **tidak di-commit** ke git.

### Hash sampel sementara (di `%TEMP%`, tidak masuk git)

* `universal_animation_librarystandard.zip` (`14,541,205` byte):
  `SHA256 = 18FF1A7215F4852B320203E8AAF02A1578B5C8EEF9027FBAEDFCEDC7B85A3AC2`
* `AnimationLibrary_Godot_Standard.glb` (`6,671,104` byte):
  `SHA256 = 1B7BF67866360665426BB99E4C71BD619F19B408453C24E30F0C3071601EEE5C`

---

## S2 — 100STYLE Dataset (Ian Mason, Sebastian Starke, Taku Komura)

* **Tanggal baca:** `2026-11-29`
* **URL primer yang dibaca:**
  1. Metadata API Zenodo resmi: <https://zenodo.org/api/records/8127870> (halaman: <https://zenodo.org/record/8127870>)
  2. Halaman resmi penulis: <https://www.ianxmason.com/100style/>
  3. Teks hukum CC BY 4.0 International: <https://creativecommons.org/licenses/by/4.0/legalcode.txt>

### Kutipan verbatim sumber primer

1. **Zenodo API record `8127870` (`https://zenodo.org/api/records/8127870`):**
   > `title: "100STYLE Dataset"`
   > `license: {"id": "cc-by-4.0"}` · `access_right: "open"`
   > `creators: Mason, Ian (MIT); Starke, Sebastian (Meta); Komura, Taku (HKU)`
   > `files:`
   > - `100STYLE.zip`: `1,468,515,354` byte (`1,400.49 MiB` / `1.47 GB`), `md5:3cf627852fd8192024c04a8d0ef49583`
   > - `100Style-Labelled-Data.zip`: `14,751,560,934` byte (`14,068.18 MiB` / `14.75 GB`), `md5:453378058265c217915e34f792ab6f58`

2. **Halaman resmi penulis (`https://www.ianxmason.com/100style/`):**
   > `For creative or commercial work please credit in an appropriate way. E.g. "The 100STYLE Dataset - Ian Mason".`
   > `This work is licensed under a Creative Commons Attribution 4.0 International License.`

3. **Kewajiban utama CC BY 4.0 (`https://creativecommons.org/licenses/by/4.0/legalcode.txt`):**
   * Boleh dibagikan, diadaptasi, dan dipakai untuk tujuan komersial selama memenuhi **Section 3(a) Attribution**: menyertakan identifikasi pencipta, pemberitahuan hak cipta/lisensi + tautan ke lisensi CC BY 4.0, serta indikasi bila materi dimodifikasi (lihat [CREDITS-GERAK.md](CREDITS-GERAK.md)).

### Hash sampel sementara (di `%TEMP%`, tidak masuk git — diunduh per berkas dari tabel resmi `ianxmason.com/100style/`)

* `Neutral_FW.bvh` (`5,504,825` byte):
  `SHA256 = 2F28800BAA299547C42C257D1C926172542A1E69B46A3D3E6AA0ADED0E9B40F6`
* `Neutral_ID.bvh` (`1,465,227` byte):
  `SHA256 = 71AEAD2E3246BDB47A5B839CB3E60E0574E9A1A046C071CC147E2922A35F259F`
* `Proud_FW.bvh` (`4,608,339` byte):
  `SHA256 = DDE403F6E8A64F1FF13689354D6B3E495C41C295FE364C620965BA98BEEB7DCA`

> **Kepatuhan L5:** Arsip penuh `100STYLE.zip` (`1,400.49 MiB`) dan `100Style-Labelled-Data.zip` (`14,068.18 MiB`) **tidak diunduh** karena melebihi batas 100 MB.

---

## S3 — CMU Graphics Lab Motion Capture Database (+ Konversi BVH cgspeed 2010)

* **Tanggal baca:** `2026-11-29`
* **URL primer yang dibaca:**
  1. Halaman utama CMU Graphics Lab Mocap: <https://mocap.cs.cmu.edu/>
  2. FAQ resmi CMU: <https://mocap.cs.cmu.edu/faqs.php>
  3. Info resmi CMU: <https://mocap.cs.cmu.edu/info.php>
  4. Resources resmi CMU: <https://mocap.cs.cmu.edu/resources.php>
  5. Berkas `READMEFIRST.txt` v1.1 (2010-06-26, Bruce Hahne / cgspeed) via mirror GitHub `una-dinosauria/cmu-mocap`: <https://raw.githubusercontent.com/una-dinosauria/cmu-mocap/master/READMEFIRST.txt>
  6. Halaman konversi pihak ketiga (disebut di §1): <https://rancidmilk.itch.io/free-character-animations>

### Kutipan verbatim sumber primer

1. **Halaman utama CMU (`https://mocap.cs.cmu.edu/`):**
   > `This dataset of motions is free for all uses.`
   > `This data is free for use in research projects. You may include this data in commercially-sold products, but you may not resell this data directly, even in converted form. If you publish results obtained using this data, we would appreciate it if you would send the citation to your published paper to jkh+mocap@cs.cmu.edu, and also would add this text to your acknowledgments section: The data used in this project was obtained from mocap.cs.cmu.edu. The database was created with funding from NSF EIA-0196217.`

2. **Catatan kualitas resmi CMU (`https://mocap.cs.cmu.edu/`):**
   > `Note: The "toe" and "hand" joints in our motions tend to be noisy, and may require some smoothing. The "finger" and "thumb" joints are added to the skeleton for editing convenience - we do not actually capture these joints' motions and any such data should be ignored.`

3. **Pernyataan konversi BVH cgspeed 2010 (`READMEFIRST.txt`, Bruce Hahne):**
   > `CMU places no restrictions on the use of the original dataset, and I (Bruce) place no additional restrictions on the use of this particular BVH conversion.`

* **Catatan keterjangkauan URL konversi cgspeed:** URL lama `https://sites.google.com/a/cgspeed.com/cgspeed/motion-capture/cmu-bvh-conversion` dan `https://www.cgspeed.com/` mengalami pemutusan koneksi TLS saat diuji pada `2026-11-29`. Karena itu, sampel `.bvh` M0 diambil dari mirror publik GitHub `una-dinosauria/cmu-mocap` yang memuat salinan utuh rilis MotionBuilder-friendly BVH 2010 beserta `READMEFIRST.txt` asli Bruce Hahne. **Aturan CMU primer (`mocap.cs.cmu.edu`) tetap mengikat**, termasuk larangan menjual ulang data secara langsung walau sudah dikonversi (L2).

### Hash sampel sementara (di `%TEMP%`, tidak masuk git)

* `07_01.bvh` (`241,649` byte, walk):
  `SHA256 = F8D82EA6ED1AAB0CB7D9EE680F476B65471E2322E1DA84ADD8A8527A2CB0B9A2`
* `82_01.bvh` (`12,132` byte, static pose):
  `SHA256 = C706BE4A0B1C8D1224B81501E06DA6D7A09B69327A2ED8D5FDB27EC6BDE321E0`
* `17_01.bvh` (`4,767,431` byte, walk with anger, frustration):
  `SHA256 = 2EAEF168DBE50D87FCC8EB5BBC8DA4BAC73AF116A92B799524CC9869B3F7BAB6`

---

## Kebijakan Penyimpanan Data (L2)

* Tidak ada berkas `.bvh`, `.glb`, `.fbx`, atau `.zip` sumber gerak yang di-commit ke repositori git ini.
* Semua sampel audit M0 disimpan sementara di `%TEMP%\aetheria_m0_samples` di luar workspace repo.
* Apabila owner menyetujui M1 (`GO M1`), folder data lokal akan ditambahkan ke `.gitignore` disertai skrip `fetch` yang mengunduh langsung dari sumber dan memverifikasi SHA-256.
