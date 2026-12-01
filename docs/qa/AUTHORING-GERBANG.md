# AUTHORING-GERBANG — Pra-Registrasi Gerbang Prompt 21

- **Tanggal pra-registrasi:** 2026-12-01
- **HEAD acuan:** `7cdb471` (2 commit di atas acuan prompt `856c8ee`: `9e7e0df`, `7cdb471`)
- **Status:** Pra-registrasi M0 (sebelum implementasi M1–M3; perubahan angka bertanda `(*)` hanya oleh owner)

---

## 1. Tabel Gerbang G1–G10

| ID | Gerbang | Ambang Pra-Registrasi | Berlaku di |
|---|---|---|---|
| **G1** | Paritas karakter lama → data | Untuk 8 preset × 7 gaya rambut × 3 yaw (`0°, 45°, 180°`) × 3 waktu (`0.0s, 0.5s, 1.2s`): keluaran akhir (matriks dunia efektif, warna RGBA, `DrawKind`, lebar outline, jumlah item) sama dengan snapshot emas dari kode lama, selisih mutlak `≤ 1e-5`. Snapshot diambil **sebelum** kode lama dihapus. | M1 |
| **G2** | Validator tahan serangan | `≥ 15` kasus per jenis artefak (karakter, modul, klip gerak): NaN/Inf, ukuran berkas `> 64 KiB` / jumlah elemen berlebih (`parts > MAX_PARTS_PER_CHAR`, `keys > 256`, `include > 4` kedalaman), id ganda, rujukan siklik, path `..`/absolut, bone/slot/kontrol tak dikenal, parameter di luar rentang — seluruhnya `Err("[PERIKSA] ...")`, nol `panic!`. | M1, M2 |
| **G3** | Tanpa hardcode kelas A | Pencarian pola `Afro\|Hijab\|Ponytail\|Jambul\|NeatPart\|SweptBack\|AFRO_HAIR\|HIJAB_PONYTAIL\|has_sword\|has_hero_cloth\|has_bowtie\|"kribo"\|"habibie"\|"nadia"` di `core/aetheria-rig/src` dan `core/aetheria-engine/src` hanya mengembalikan baris di tes/fixture; **nol** arm `_ =>` yang membuat identitas; daftar `presets`/`describe` dihasilkan dari data (nol array literal nama panggung/aksi/preset). | M1, M3 |
| **G4** | Gagal lantang | Setiap jenis id tak dikenal (preset karakter, modul, slot palet, bone, kontrol gerak, klip gerak, panggung) → `Err("[PERIKSA] ...")` yang menyebut field, batas, dan daftar nilai valid (maks 20); minimal 1 tes unit per jenis. | M1, M2 |
| **G5** | Bukti cakupan tidak sempit | Satu commit terpisah menambah `≥ 3` karakter, `≥ 3` modul (mis. rambut kuncir ganda, topi, aksesori pegang), `≥ 2` klip gerak **hanya berkas JSON**: `git diff --stat -- '*.rs'` untuk commit tersebut **kosong**; render smoke 4 sudut (tanpa GPU: `Terblokir`). | M3 |
| **G6** | Ringan (lebih ringan dari MCP) | `(*)` JSON karakter/modul `≤ 6 KiB` (`6.144` byte UTF-8); `(*)` klip gerak 4 detik `≤ 4 KiB` (`4.096` byte UTF-8); alur LLM = `1` penulisan berkas + `≤ 2` panggilan verifikasi per artefak; `(*)` respons verifikasi JSON tanpa gambar `≤ 4 KiB` (`4.096` byte); `(*)` `.aetheria/reference/RIG_API.md` `≤ 16 KiB` (`16.384` byte). | M3 |
| **G7** | Gerak dari data tidak lebih buruk | `joy_dance` ditulis ulang sebagai klip data; metrik `qa` (`ikFootDriftMaxM`, `groundPenetrationMaxM`, `ikClampFrames`) `≤` versi kode; frame dengan sendi melewati batas anatomis `= 0`; `(*)` kecepatan sudut puncak tulang `≤ 14.0 rad/s` (`~802°/s`); jerk sudut puncak (`rad/s³`) dilaporkan; RMS lintasan efektor akhir vs versi kode dilaporkan (bukan gerbang kemiripan). | M2 |
| **G8** | Determinisme CPU | Hash FNV-1a 64-bit identik pada 2 panggilan dalam 1 proses **dan** 2 proses terpisah (mesin sama) untuk: (a) matriks dunia 22 tulang pada 8 waktu tetap, (b) offset fisika sekunder, (c) RGBA decal. Hash PNG render GPU hanya dilaporkan. | M1, M2 |
| **G9** | Tanpa regresi | `cargo test -p aetheria-rig --lib` lulus (jumlah tes `≥ 58` pada HEAD `7cdb471`; tes GPU tanpa adapter = `Terblokir`), `npm run typecheck`, `npm run build`, `(cd apps && npx vitest run)` (`≥ 39` file / `149` tes), E2E AGENTS §3.3 (engine hidup, jalur sukses + jalur gagal, `2×` berturut-turut). Spec lama berperilaku sama kecuali perubahan kontrak yang dicatat. | Semua |
| **G10** | Kebersihan | `git diff --stat` dilampirkan; `Cargo.lock` tidak berubah; file baru/ubah `≤ ~500` baris atau beralasan kohesi; tanpa berkas `.vrm`/`.glb`/gambar acuan di git; tanpa `--release`. | Semua |

---

## 2. Metode Pengukuran G6 & G7

- **G6 (Ukuran Byte & Jumlah Panggilan):**
  - Ukuran byte diukur langsung dengan `fs::metadata(path).len()` (UTF-8 mentah termasuk whitespace standar JSON, atau minified jika dicatat eksplisit — keduanya dilaporkan).
  - Respons verifikasi diukur dengan `serde_json::to_string(&resp).len()` tanpa payload base64 gambar.
  - Jumlah panggilan dihitung dari urutan langkah skrip E2E: `1` operasi tulis spec + `1..2` panggilan `rig_studio` (`qa` / `preview` / `design_preview`).
- **G7 (Kinematika & Batas Gerak):**
  - Sampel 30 fps sepanjang durasi klip `joy_dance` (6,0 detik = 180 frame).
  - Kecepatan sudut tulang dihitung per pasangan frame berurutan: `omega = 2 * acos(|dot(q_t, q_{t-1})|) / dt`.
  - Jerk sudut dihitung sebagai turunan orde-3 numerik sudut sendi (`rad/s³`).
  - Batas sendi: engsel siku/lutut 1-DOF dalam rentang anatomis (`[0°, 145°]`), nol `NaN`/`Inf`.
