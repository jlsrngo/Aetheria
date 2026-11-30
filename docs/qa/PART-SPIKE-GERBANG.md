# Gerbang Pra-Terdaftar — Spike "Mesin Lukis Terbuka" (`aetheria-rig`)

- **Tanggal pendaftaran:** 2026-11-30
- **Commit HEAD acuan:** `93ca8e6`
- **Status:** Menunggu pengesahan owner di STOP-0 (perubahan hanya oleh owner, dicatat bertanggal).

## Tabel Gerbang (G1–G8)

| ID | Gerbang | Ambang | Berlaku di |
|---|---|---|---|
| G1 | Determinisme artefak CPU: hash byte (a) RGBA decal, (b) `MeshData` (vertices+indices) dari spec yang sama | Identik pada 2 panggilan dalam satu proses **dan** 2 proses terpisah (mesin sama). Hash PNG render GPU dilaporkan, **tidak** menjadi gerbang lintas-mesin. | M1, M2 |
| G2 | Validator menolak spec berbahaya | ≥ 12 kasus (NaN, ±inf, ukuran ≤ 0 atau > batas, tulang tak dikenal, id ganda, rujukan siklik, `..`/path absolut, > batas jumlah op, kanvas > 1024², warna bukan hex, kedalaman rel > batas) semuanya `Err`, tanpa panic. | M1, M2 |
| G3 | Anggaran | Decal 512² ≤ 500 ms di build debug (laporkan angkanya) · ≤ 4.000 vertex per bagian · ≤ 20.000 vertex tambahan per karakter · ≤ 256 op per decal. | M1, M2 |
| G4 | Ikut rig | Pada klip `walk` 120 frame (via `eval_actor_pose_public` + `WorldSkeleton::solve`): galat jangkar `norm(anchor_bagian − (bone_pos + bone_rot*offset*scale))` ≤ 1e-4 m; jarak pusat AABB bagian ke tulangnya ≤ 1,0 m × scale pada semua frame; tidak ada NaN. | M2 |
| G5 | Render smoke | 4 sudut × 3 target tanpa error wgpu; jumlah piksel non-latar dengan bagian > tanpa bagian; tanpa NaN. Tanpa adapter GPU → **Terblokir** (G5 dan lembar A/B), G1–G4 tetap dikerjakan. | M2 |
| G6 | Arah terhadap baseline (diagnostik, bukan bukti kemiripan) | `chamfer_palet(M2) ≤ chamfer_palet(M0)` dan `IoU(M2) ≥ IoU(M0) − 0,02`. | M2 |
| G7 | Tanpa regresi | `cargo test -p aetheria-rig` lulus sebelum dan sesudah dengan jumlah tes yang sama atau lebih; render preset yang sama **tanpa** spec bagian = hash byte identik dengan sebelum perubahan. | M2 |
| G8 | Kebersihan | `git diff --stat` dilampirkan; tiap berkas baru ≤ ~500 baris atau beralasan; `Cargo.lock` tak berubah; tanpa `--release`; tanpa berkas acuan/keluaran besar di git. | semua |

## Matriks Keputusan (Usulan — Disahkan Owner di STOP-0)

| Hasil | Arti |
|---|---|
| ≥ 2 dari 3 target dinilai owner "cukup mirip" dari ≥ 3 dari 4 sudut, G1–G5, G7, G8 lulus | Spike mendukung lanjut ke M3 dan perancangan penuh |
| Mirip tetapi jumlah op/putaran validator per target tinggi (lihat M3) | Arah benar, kosakata/operator perlu diperkaya sebelum LLM dilibatkan |
| < 2 target mirip walau G-lulus | Bentuk terbuka tidak sepadan; kembali ke kosakata tertutup yang lebih kaya |
| Ada G yang gagal | Perbaiki atau laporkan alasan; jangan menyimpulkan soal kemiripan |

## Batas Validasi Pra-Terdaftar (Lampiran B)

- Bagian ≤ 24 per karakter
- Op ≤ 256 per decal
- Kanvas decal ≤ 1024²
- Ukuran per sumbu ∈ [0,005 ; 2,0] m
- Koordinat decal ∈ [−1024 ; 2048]
- Kedalaman `rel` ≤ 4
- `repeat.count` ≤ 64
- Semua angka terhingga (`is_finite`)
- `bone` ∈ 22 nama `BoneId`
- Rujukan `paint` hanya path relatif di dalam workspace spike (path guard)
- Warna hanya `#RRGGBB` / `#RRGGBBAA`

## Aturan Pemetaan Palet Baseline M0 (Tetap, Pra-Terdaftar)

1. Ekstrak mask latar-depan acuan dengan key-color sudut (`detect_corner_key_rgb` + `soft_matte_key_frame`, toleransi `0.14`).
2. Bagi bounding box latar-depan menjadi 5 pita vertikal:
   - `hair`: 0%–22% tinggi bbox
   - `skin`: 22%–38% tinggi bbox
   - `shirt`: 38%–62% tinggi bbox
   - `pants`: 62%–82% tinggi bbox
   - `shoes`: 82%–100% tinggi bbox
3. Untuk tiap pita, hitung rata-rata klaster OKLab dominan (k-means deterministik `k=3`, inisialisasi farthest-point deterministik) dan konversi ke `#RRGGBB` untuk `style_override` preset `aria`.
