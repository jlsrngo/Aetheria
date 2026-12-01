# LISENSI-MODEL-KARAKTER — Audit Lisensi Primer Model Uji Jalur A (Prompt 20 M0)

- **Tanggal pembacaan:** 2026-12-01
- **Prinsip:** Tidak ada berkas `.vrm`/`.glb` yang di-commit ke git (seluruh model disimpan di `scratch/vrm_test/`, gitignored). Keluaran aplikasi hanya berupa gambar/video (PNG/MP4), bukan ekspor mesh hasil deformasi.

---

## 1. `Seed-san.vrm` — **TERVERIFIKASI (VRM Public License 1.0)**

- **Sumber primer:** `https://github.com/vrm-c/vrm-specification/tree/master/samples/Seed-san`
- **README primer:** `https://raw.githubusercontent.com/vrm-c/vrm-specification/master/samples/Seed-san/README.md` (dibaca 2026-12-01)
  > "License Information: VRM Public License 1.0 (`https://vrm.dev/en/licenses/1.0/index`). Seed-san model by VirtualCast, Inc."
- **Metadata `VRMC_vrm.meta` tertanam (dibaca langsung dari berkas lokal 2026-12-01):**
  - `authors`: `["VirtualCast, Inc."]`
  - `copyrightInformation`: `"VirtualCast, Inc."`
  - `licenseUrl`: `"https://vrm.dev/licenses/1.0/"`
  - `avatarPermission`: `"everyone"`
  - `commercialUsage`: `"corporation"`
  - `allowRedistribution`: `true`
  - `modification`: `"allowModificationRedistribution"`
  - `creditNotation`: `"required"` (**wajib mencantumkan kredit `VirtualCast, Inc.`**)
- **Berkas lokal (`scratch/vrm_test/Seed-san.vrm`):** `10.917.800` byte (`10,92 MB`), SHA-256: `624d0d554bc205bbdc33e22a68a2c3c20edebb3e573011ead8878a65e5329b23`.

---

## 2. `VRM1_Constraint_Twist_Sample.vrm` (VRoid / pixiv Inc.) — **TERVERIFIKASI (VRM Public License 1.0)**

- **Sumber primer:** `https://github.com/vrm-c/vrm-specification/tree/master/samples/VRM1_Constraint_Twist_Sample`
- **README primer:** `https://raw.githubusercontent.com/vrm-c/vrm-specification/master/samples/VRM1_Constraint_Twist_Sample/README.md` (dibaca 2026-12-01)
  > "License Information: VRM Public License 1.0 (`https://vrm.dev/licenses/1.0/`). (c) 2022 pixiv Inc."
- **Metadata `VRMC_vrm.meta` tertanam (dibaca langsung dari berkas lokal 2026-12-01):**
  - `authors`: `["pixiv Inc."]`
  - `copyrightInformation`: `"(c) 2022 pixiv Inc."`
  - `licenseUrl`: `"https://vrm.dev/licenses/1.0/"`
  - `avatarPermission`: `"everyone"`
  - `commercialUsage`: `"corporation"`
  - `allowRedistribution`: `true`
  - `modification`: `"allowModificationRedistribution"`
  - `creditNotation`: `"unnecessary"`
  - `allowAntisocialOrHateUsage`: `false`
- **Konvensi nama material VRoid nyata (`[DIBACA]` dari chunk JSON):**
  `Body_00_SKIN`, `Face_00_SKIN`, `Bottoms_01_CLOTH`, `Tops_01_CLOTH`, `Shoes_01_CLOTH`, `Hair_00_HAIR`, `HairBack_00_HAIR`, `FaceMouth_00_FACE`, `FaceEyeline_00_FACE`, `FaceBrow_00_FACE`, `EyeIris_00_EYE`, `EyeWhite_00_EYE`, `EyeHighlight_00_EYE`.
- **Berkas lokal (`scratch/vrm_test/VRM1_Constraint_Twist_Sample.vrm`):** `10.776.032` byte (`10,78 MB`), SHA-256: `12c2b97e95e700783a6a550dc0eee2d7880aeedccef9ae67bc4c5a2f0f2631a2`.

---

## 3. Teks Primer VRM Public License 1.0 (Kutipan)

- **URL primer:** `https://vrm.dev/en/licenses/1.0/index.html` (dibaca 2026-12-01, 16.497 karakter)
  > "By exercising the Licensed Rights (as defined below), You (as defined below) accept and agree to be bound by the terms and conditions of this VRM Public License 1.0 ... 'Adapted Work Data' means a VRM file subject to Copyright and Similar Rights that is derived from or based upon the Licensed Work Data..."
- **Catatan ekspor mesh hasil deformasi:** Karena Aetheria hanya merender keluaran gambar/video (PNG/MP4) dan **tidak** mengekspor ulang berkas `.vrm`/`.glb` hasil deformasi, tidak ada distribusi *Adapted Work Data* mesh.

---

## 4. VRoid Studio Sample Models (`AvatarSample_D`, `Base Female`) — **TIDAK DIPAKAI (HTTP 403 langsung + larangan pembangun karakter di pedoman resmi)**

- **Percobaan akses HTTP langsung:** `https://vroid.com/en/studio/guidelines` → mengembalikan `HTTP Error 403: Forbidden` (anti-bot/WAF pada fetch langsung, tanggal 2026-12-01).
- **Ringkasan pedoman resmi (`vroid.com/en/studio/guidelines` & `vroid.pixiv.help` via `search_web`, tanggal 2026-12-01):**
  - Model bawaan/preset VRoid Studio modern (`AvatarSample_A..Z`, `Base Female` v1.0+) **bukan CC0** — hak cipta tetap dimiliki pixiv Inc.; hanya sebagian model era Beta (`AvatarSample_D` / *Darkness_Shibu*, `β Ver AvatarSample_1..2`) yang dulu pernah berlisensi CC0 pada fase Beta sebelum diubah di rilis v1.0.
  - Pedoman VRoid Studio juga **melarang penggunaan data/komponen VRoid Studio untuk membangun aplikasi/alat pembuat karakter otomatis** (*character generation tools*) serta mewajibkan lisensi terpisah jika aplikasi mengekspor mesh VRoid hasil deformasi.
- **Keputusan arsitektur:** Kita **tidak** memakai maupun mendistribusikan `AvatarSample_D` / `Base Female`; seluruh pipeline Jalur A M0–M3 memakai 2 model sampel resmi **VRM Public License 1.0** yang teks primernya terbaca utuh di atas (`Seed-san.vrm` dan `VRM1_Constraint_Twist_Sample.vrm`, total `21,70 MB` `< 100 MB`).
