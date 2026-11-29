# Kredit & Atribusi Data Gerak (L3)

Berkas ini mencatat atribusi resmi sesuai gerbang **L3** Prompt 18 untuk seluruh klip sumber gerak aktif pada [`core/aetheria-rig/motion_library.json`](../../core/aetheria-rig/motion_library.json). **Sertakan blok yang relevan pada setiap distribusi aplikasi atau keluaran video** yang memakai klip terkait.

---

## 1. S2 — 100STYLE Dataset (Wajib — CC BY 4.0 International)

> **Status pemakaian saat ini:** `AKTIF di motion_library.json (cache lokal ter-.gitignore via scripts/fetch-motion-samples.mjs)`

**Teks atribusi wajib (untuk karya kreatif / komersial / rilis aplikasi):**

```text
Motion capture data includes clips adapted from "The 100STYLE Dataset" by Ian Mason,
Sebastian Starke, and Taku Komura (https://zenodo.org/record/8127870,
https://www.ianxmason.com/100style/), licensed under Creative Commons Attribution 4.0
International (CC BY 4.0, https://creativecommons.org/licenses/by/4.0/).
Changes made: frame-window trimming using Frame_Cuts.csv, XSens->22-bone Aetheria Rig
retargeting, leg-proportion scaling, +Z heading alignment, and C2 stance foot-locking.
```

**Sitasi akademis (bila digunakan dalam publikasi/laporan teknis):**

```bibtex
@article{mason2022local,
  author    = {Mason, Ian and Starke, Sebastian and Komura, Taku},
  title     = {Real-Time Style Modelling of Human Locomotion via Feature-Wise Transformations and Local Motion Phases},
  year      = {2022},
  publisher = {Association for Computing Machinery},
  address   = {New York, NY, USA},
  volume    = {5},
  number    = {1},
  doi       = {10.1145/3522618},
  journal   = {Proceedings of the ACM on Computer Graphics and Interactive Techniques},
  month     = {may},
  articleno = {6}
}
```

**Daftar klip S2 yang aktif di `motion_library.json`:**

| Clip ID (`motion_library.json`) | Berkas Asal | Rentang Frame | Modifikasi |
|---|---|---|---|
| `s2_walk_neutral` | `Neutral_FW.bvh` | `477..=717` (`4.00s`, 60 fps) | Potong segmen jalan lurus (`Frame_Cuts.csv`), retargeting + grounding + foot-lock |
| `s2_idle_neutral` | `Neutral_ID.bvh` | `655..=895` (`4.00s`, 60 fps) | Potong segmen idle (`Frame_Cuts.csv`), retargeting + grounding + foot-lock |
| `s2_walk_proud` | `Proud_FW.bvh` | `617..=857` (`4.00s`, 60 fps) | Potong segmen jalan lurus (`Frame_Cuts.csv`), retargeting + grounding + foot-lock |
| `s2_walk_depressed` | `Depressed_FW.bvh` | `4730..=4970` (`4.00s`, 60 fps) | Potong segmen jalan lurus (`Frame_Cuts.csv`), retargeting + grounding + foot-lock |

---

## 2. S3 — CMU Graphics Lab Motion Capture Database (Diminta CMU)

> **Status pemakaian saat ini:** `AKTIF di motion_library.json (cache lokal ter-.gitignore via scripts/fetch-motion-samples.mjs; tidak didistribusikan ulang sebagai berkas aset mentah)`

**Teks acknowledgment resmi CMU (`https://mocap.cs.cmu.edu/`):**

```text
The data used in this project was obtained from mocap.cs.cmu.edu.
The database was created with funding from NSF EIA-0196217.
```

**Catatan konversi BVH (cgspeed 2010 oleh Bruce Hahne):**

```text
BVH conversion by Bruce Hahne (cgspeed 2010 MotionBuilder-friendly CMU BVH release).
Note: Raw or converted CMU motion files are NOT resold or redistributed as standalone assets.
```

**Daftar klip S3 yang aktif di `motion_library.json`:**

| Clip ID (`motion_library.json`) | Subjek / Trial | Rentang Frame | Modifikasi |
|---|---|---|---|
| `s3_walk_straight` | `07_01.bvh` (walk) | `1..=316` (`2.625s`, 120 fps) | Lewati frame-0 T-pose cgspeed, skala proporsi kaki, grounding + foot-lock |
| `s3_idle_standing` | `77_02.bvh` (standing) | `1..=481` (`4.000s`, 120 fps) | Lewati frame-0 T-pose cgspeed, potong 4s berdiri, grounding + foot-lock |
| `s3_walk_brisk` | `07_12.bvh` (brisk walk) | `1..=263` (`2.192s`, 120 fps) | Lewati frame-0 T-pose cgspeed, skala proporsi kaki, grounding + foot-lock |

---

## 3. S1 — Quaternius Universal Animation Library (Standard — CC0 1.0)

> **Status pemakaian saat ini:** `[BELUM DIPAKAI — cadangan opsional non-lokomosi]`

CC0 1.0 Universal **tidak mewajibkan atribusi**, namun catatan asal tetap dicatat untuk ketertelusuran:

```text
Universal Animation Library (Standard) by Quaternius
(https://opengameart.org/content/universal-animation-library,
https://quaternius.com/packs/universalanimationlibrary.html),
dedicated under CC0 1.0 Universal (https://creativecommons.org/publicdomain/zero/1.0/)
per bundled License.txt (SHA256 arsip: 18FF1A7215F4852B320203E8AAF02A1578B5C8EEF9027FBAEDFCEDC7B85A3AC2).
```
