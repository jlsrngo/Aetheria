# KARAKTER-JALUR-A-GERBANG — Pra-Registrasi Gerbang Prompt 20

- **Tanggal pra-registrasi:** 2026-12-01
- **HEAD acuan:** `7cdb471` (7 commit di atas acuan prompt `c5d8ac5`: `e9ed7e8`, `6154de6`, `990a21e`, `3a783d8`, `856c8ee`, `9e7e0df`, `7cdb471`)
- **Selisih HEAD penting sejak `c5d8ac5`:**
  - `856c8ee` sudah menambahkan `render_profile`, `painterly_strength`, `part_set`, `inline_part_set`, `control_rig_keys`, `marker_track_path` ke `schema.rs`, menyambungkan `render_profile`/`painterly_strength` di `rig_bridge/mod.rs`, serta menambah `vrm_extensions.rs` dan `gltf_retarget_ext.rs`.
  - `7cdb471` memperbaiki regresi bercak bayangan hitam MToon di `gltf_actor.rs` dan `toon.wgsl`.
  - Catatan aturan Prompt 20 §2: `renderer.rs` dan `shaders/*` memang sempat diubah di commit terdahulu (`dbf131f`, `dd0ccd6`, `856c8ee`, `7cdb471`); di M0 ini **tidak ada** perubahan kode inti apa pun, dan owner diminta mengonfirmasi izin perubahan renderer/shader tersebut di STOP-0.

---

## 1. Parameter Uji Tetap M0 (Ditulis Sebelum Render)

- **Resolusi lembar turnaround 8 sudut:** 4×2 tile × `448×672` px (`1792×1344` px total), sudut `0°, 45°, 90°, 135°, 180°, 225°, 270°, 315°`.
- **Kamera turnaround:** `eye = (0.0, 0.92, 2.75)`, `target = (0.0, 0.82, 0.0)`, `fov_deg = 34.0`.
- **Pencahayaan:** `light_dir = normalize(0.55, 0.78, 0.55)`, latar kertas `BG_PAPER = [0.875, 0.835, 0.695, 1.0]`.
- **Profil yang dibandingkan (lembar buta):** `Legacy` (`painterly = 0.0`) vs `NprV2` (`painterly = 0.55`) pada `Seed-san.vrm` dan `VRM1_Constraint_Twist_Sample.vrm`.
- **Batas lebar outline maksimum (G5, pra-registrasi sebelum render):** `≤ 0.015 m` (`15 mm` ruang dunia, sesuai clamp VRM MToon di `gltf_model.rs`).

---

## 2. Tabel Gerbang G1–G9

| ID | Gerbang | Ambang Pra-Registrasi | Berlaku di |
|---|---|---|---|
| **G1** | Determinisme artefak CPU | Hash FNV-1a byte identik pada 2 panggilan dalam 1 proses **dan** 2 proses terpisah (mesin sama) untuk: (a) RGBA tekstur setelah recolor/decal, (b) posisi vertex hasil skinning pada frame tetap. Hash PNG GPU hanya dilaporkan. | M1, M2 |
| **G2** | Validator menolak input berbahaya | `≥ 12` kasus (NaN/Inf, ukuran di luar batas, path `..`/absolut, material tak dikenal, id ganda, op/decal berlebih, tekstur `> 2048²`, `scale` proporsi di luar batas, rujukan siklik, nama tulang tak dikenal) → seluruhnya `Err("[PERIKSA] ...")`, nol `panic!`. | M2, M3 |
| **G3** | Anggaran | Komposit decal tekstur `2048²` `≤ 500 ms` di build debug; `≤ 16` decal per model; `≤ 24` parts per karakter. | M2 |
| **G4** | Aksesori menempel ke sendi VRM | Jarak jangkar bagian ke sendi VRM target `≤ 1 cm` (`0.01 m`) pada `idle` dan `≤ 1 cm` pada 120 frame `walk`; nol `NaN`. | M2 |
| **G5** | Bebas artefak terukur (8 sudut, `idle` & `walk`) | Nol `NaN`; lebar outline maksimum `≤ 0.015 m`; jumlah segitiga terbalik dilaporkan (bukan gerbang karena kain 2-sisi). Tanpa GPU: `Terblokir`. | M0, M2 |
| **G6** | Penguncian perilaku saat refactor | Hash posisi vertex hasil skinning `Seed-san.vrm` identik sebelum vs sesudah M1 pada `≥ 6` frame × 2 aksi (`idle`, `joy_dance`) dengan profil model lama. | M1 |
| **G7** | Tidak ada kopling nama node | Pencarian `robo_\|bagpack\|bag_rope\|huku` di `core/aetheria-rig/src` hanya mengembalikan baris di data profil/fixture/tes; `gltf_actor.rs` dan modul hasil pecahannya masing-masing `≤ ~500` baris. | M1 |
| **G8** | Tanpa regresi spec lama | `cargo test -p aetheria-rig --lib` lulus (`≥ 58` tes), render spec lama tanpa field baru = hash byte identik pada mesin sama, `npm run typecheck`, `npm run build`, `(cd apps && npx vitest run)`, E2E AGENTS §3.3. | M1, M3 |
| **G9** | Kebersihan | `git diff --stat` dilampirkan; `Cargo.lock` tidak berubah; tanpa model/gambar acuan di git; tanpa `--release`. | Semua |
