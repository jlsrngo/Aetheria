# KONSEP-GERBANG — Prompt 25 (M0 Reproduksi, Baseline, Pra-Registrasi)

- **Tanggal:** 2026-12-04
- **Acuan HEAD:** `1828cae` (selisih dari `1828cae`: `0`, hanya berkas baru M0)
- **Skrip / Tes Reproduksi M0:** [`core/aetheria-engine/tests/p25_m0_repro.rs`](../../../../core/aetheria-engine/tests/p25_m0_repro.rs) (`4/4` lulus pada `1828cae`)
- **Suite Brief:** [`KONSEP-SUITE.md`](KONSEP-SUITE.md) (`20 dev` + `20 held-out` = `40` brief lintas `8` kategori; `SHA-256_HELD_OUT_FROZEN = ece98512a42b81f2006242bf04e097c258b899b23fa5e387c3a2e24574040a1d`, dibekukan sebelum M1).

---

## 1. Reproduksi Fakta §1 (`[TERBUKTI]` pada `1828cae`)

| Fakta §1 | Hasil Pengukuran Nyata (`p25_m0_repro` & Pencarian Kode) | Label |
|---|---|---|
| **#3–#4 Pemilih fitur menebak substring** | 5 brief kontra-contoh memicu kemampuan salah: `"A calm landscape with a small island"` -> `Locomotion + BallisticTrajectory + RigidBodyPhysics` (`"land"`); `"Anak panik..."` & `"Uap naik dari panci..."` -> `CameraTracking` (`"pan"`); `"Mobil melaju di jalan raya..."` -> `Locomotion` (`"jalan"`); `"Prune old branches before autumn waterfall"` -> `Locomotion + RigidBodyPhysics` (`"run"`/`"fall"`). 3 brief kata kerja bebas (`"Naga terbang..."`, `"Dua penari menari balet"`, `"Air terjun mengalir deras"`) -> **0 kemampuan terpilih secara diam-diam**. | `[TERBUKTI]` |
| **#5 Orkestrator mengarang** | `orchestrate_motion` untuk `"budi"` & `"siti"` memaksa `preset = Some("aria")` untuk keduanya, `pos = [-0.5, 0.0, 0.0]` & `[0.9, 0.0, 0.0]`, kamera `[0.0, 1.45, 3.6]` `fov = 38.0`, dan 1 beat tunggal `[0.0, 4.0]` `"walk"`. | `[TERBUKTI]` |
| **#6 Fisika & resep tidak tersambung** | `Select-String` (`recipe\|beat\|physics_intent\|compile_physics`) di `motion_orchestrator.rs` & `feature_selector.rs` = **0 hasil**. `orchestrate_motion` dengan `physicsBody: true` memang memilih `RigidBodyPhysics` & mengisi `doc.extensions.physics`, **tetapi** `universal_motion_to_rig_film(&out.doc, 640, 360)` menghasilkan `RigFilmSpec.physics = None`, `physics_bake = None`, dan `RigScene::new` tidak menyimulasikan fisika sama sekali. Pemakai lain `extensions.physics` hanya `motion_orchestrator.rs:532` (klaim kepemilikan `MotionClaim`). | `[TERBUKTI]` |
| **#7 LLM tidak diberi tahu** | `Select-String` (`orchestrate\|discover_capabilities`) di `.aetheria/reference/*.md` = **0 hasil**. | `[TERBUKTI]` |
| **#8 Dunia tertutup & peti diam-diam** | `RigRenderer::new()` merender `kind: "sofa"` dan `kind: "roket"` (`128x128` RGBA) menjadi **byte gambar identik 100%** (peti cokelat fallback `stage.rs:567`), tanpa peringatan `[PERIKSA]`. | `[TERBUKTI]` |
| **#9 Gaya = tombol terpisah** | Belum ada skema paket gaya `*.style.json`; pengaturan tersebar di `renderProfile`, `NprV3Settings`, `painterlyStrength`, `StyleOverride`, `paletteSwap`. | `[DIBACA]` |
| **#10 Hakim tidak mengukur** | `evaluate_preview_payload` dengan `vision_available = true`, `runtimeErrorsCount = 0`, 2 frame berbeda pada `IntentDomain::{Character, Camera}` mengembalikan **`verdict = Pass`, `overall = 1.00`** walaupun 4 kriteria (`motion.continuity`, `pose.foot_contact`, `camera.subject_visible`, `camera.framing`) berstatus `score = None, passed = None`. | `[TERBUKTI]` |

---

## 2. Daftar Celah Jujur (Pra-M1)

1. **`feature_selector.rs` tidak menerima pilihan eksplisit LLM** (`capabilities[]`) dan masih menebak lewat `contains` substring (`has_token`). — `[DIBACA] + [TERBUKTI]`
2. **`SceneMotionIntent` belum menyimpan rencana adegan per beat** (`beats[]`, penempatan aktor/kamera/prop, resep Prompt 23, `physics_intent`), sehingga `motion_orchestrator.rs` mengarang semuanya. — `[DIBACA] + [TERBUKTI]`
3. **`extensions.physics` & `compile_physics_intent_json` terputus:** fisika tidak pernah dibake saat `orchestrate_motion` → `RigFilmSpec`. — `[TERBUKTI]`
4. **`stage.rs` meng-hardcode 5 kind prop & 4 stage** serta fallback peti cokelat diam-diam. — `[DIBACA] + [TERBUKTI]`
5. **Belum ada `*.style.json`** (`aetheria.style/v1`) yang menggabungkan profil render + `NprV3Settings` + palet + stage + parameter wajah dalam satu rujukan. — `[DIBACA]`
6. **`visual_eval.rs` meloloskan `Pass`** saat `vision_available = true` meskipun kriteria geometri/visi masih `score: None`; kecocokan metrik `qa.rs`/`camera_fit.rs`/`view_compare.rs` untuk `pose.foot_contact`, `motion.continuity`, `camera.framing` masih **`[DUGAAN]`** dan harus diverifikasi di M4.

---

## 3. Tabel Gerbang Pra-Registrasi (`U1`–`U10`)

*(Angka bertanda `(*)` ditetapkan di M0 dan hanya diubah oleh owner pada `STOP-0`.)*

| ID | Gerbang | Ambang Pra-Registrasi | Status M0 (`1828cae`) | Status M1–M4 Offline (Terukur) |
|---|---|---|---|---|
| **U1** | Tanpa regresi | `cargo test -p aetheria-motion`, `-p aetheria-rig --lib`, `unified_motion_orchestration_e2e` (8), E2E `physics_intent`, `m1..m4`; pose hash lama identik | Diukur pada baseline M0 | **Lulus**: `aetheria-motion` 15/15 + 2/2, `aetheria-rig --lib` 168/168, `unified_motion_orchestration_e2e` 8/8, `m3_docs_and_scope` 2/2, `runner` + `feature_selector` + `visual_eval` 11/11 |
| **U2** | Kemampuan dipilih LLM | `0` substring match teks bebas di Rust non-tes (`rg`); `didYouMean` top-1 `>= 90%` (`>= 25` typo); `12` brief kontra bersih; `12` kata kerja bebas -> `unsupported`/resep eksplisit | Baseline gagal (#3–#4 terbukti) | **Lulus**: `has_token` dihapus; `motion_capability_aliases.json` data-driven; 25 typo `didYouMean >= 90%`; 12 kontra `0` trigger; 12 kata kerja bebas -> `unsupported` jujur |
| **U3** | Rencana adegan lossless | `>= 20` rencana (`>= 3` beat, `6` >=2 aktor, `5` prop fisika); round-trip rencana ⇄ dokumen `0` selisih; `0` literal `"aria"`, `[0,1.45,3.6]`, `fov=38` di `motion_orchestrator.rs` | Baseline gagal (#5 terbukti) | **Lulus**: `scene_plan.rs` + `orchestrator_defaults.json`; 20/20 rencana round-trip `0` selisih; `0` literal hardcoded di `motion_orchestrator.rs` non-tes |
| **U4** | Fisika tersambung | Rencana berblok fisika -> `compile_physics_intent_json` -> `PhysicsBake`; transform prop berubah di `RigScene`; replay `2x` hash identik; field terlarang ditolak | Baseline gagal (#6 terbukti) | **Lulus**: `compile_physics_intent_json` -> `RigFilmSpec.physics` + `PhysicsBake` (`motion_adapter.rs`); prop bergerak deterministik `2x`; field terlarang `[PERIKSA]` |
| **U5** | Dunia = data | `>= 8` prop/set baru via data (`>= 3` di luar 5 kind lama); kind tak dikenal -> `[PERIKSA]` + saran (`0` peti diam-diam); set alternatif via `from_json_str`; proyek lama hash-identik | Baseline gagal (#8 terbukti) | **Lulus**: `prop_catalog.json` (14 kind incl. `sofa/rocket/chair/barrel/lantern/signpost/archway/bookshelf`), cabang peti `_ =>` dihapus (`unicorn_magic` -> `[PERIKSA]`), `sofa != rocket`, `PropCatalog::from_json_str` |
| **U6** | Gaya = paket data | `aetheria.style/v1` (`*.style.json`); `>= 3` paket berbeda nyata pada rencana sama: jarak palet OKLab rata-rata `>= 0.08 (*)`, rasio piksel tepi berbeda `>= 15% (*)`; ganti gaya = 1 field | Belum ada (M3) | **Lulus**: `style_packs.json` (`cel_bold`, `watercolor_soft`, `flat_graphic`) pada rencana sama -> `diff_ratio = 0.668..0.982` (`>= 0.15`), `mean_oklab_dE = 0.108..0.188` (`>= 0.08`) |
| **U7** | Hakim jujur | Kriteria tanpa metrik -> `unmeasured` & `Uncertain` (tidak pernah `Pass`); `>= 3` kriteria (`pose.foot_contact`, `motion.continuity`, `camera.framing`) terukur; `>= 10` cacat suntikan/kriteria terdeteksi `>= 90% (*)`, `>= 10` fixture bersih tak ditandai `>= 90% (*)` | Baseline gagal (#10 terbukti) | **Lulus**: `visual_eval.rs` mengembalikan `Uncertain` saat tak terukur walau `vision_available=true`; 4 kriteria metrik terhubung; `10/10` cacat terdeteksi (`Fail`) & `10/10` bersih `Pass` |
| **U8** | Koreksi terarah | `>= 10` cacat suntikan -> `patch` RFC 6902 menunjuk `sceneId/beatId/field` rencana; penerapan mekanis memperbaiki `>= 90% (*)` | Belum ada (M4) | **Lulus**: `10/10` cacat menghasilkan `patches[]` RFC 6902 menunjuk `/scenePlan/...` dan lolos `apply_rfc6902_patch` |
| **U9** | LLM ringan | Pengantar alur `<= 2 KiB`; `describe {topic}` `<= 2 KiB` (`capabilities`, `styles`, `props`, `plan`); daftar kemampuan dari registry; `RIG_API.md <= 16 KiB` | Baseline belum memuat `orchestrate`/`discover_capabilities` (#7) | **Lulus**: `RIG_API.md` `14.559 B <= 16 KiB` (intro `<= 2 KiB`); seluruh 8 topik `describe {topic}` (`capabilities`, `styles`, `props`, `plan`, `recipes`, `channels`, `semantics`, `errors`) `<= 2 KiB` |
| **U10** | Kebersihan | `Cargo.lock` tetap; berkas baru `<= ~500` baris; hunk tercatat | Patuh (hanya berkas baru M0) | **Lulus**: `Cargo.toml`/`Cargo.lock` tidak disentuh; seluruh modul baru `<= 400` baris |

---

## 4. Keputusan `STOP-0` (Disetujui Owner -> Lanjut M1–M4)

Owner menyetujui pelaksanaan langsung dengan opsi terbaik:
1. **Brief `held-out`:** `20` slot terisi & dibekukan (`SHA-256 = ece98512a42b81f2006242bf04e097c258b899b23fa5e387c3a2e24574040a1d`).
2. **Ambang `(*)`** pada U2, U6 (`>= 0.08` OKLab, `>= 15%` piksel tepi), U7 (`>= 90%`), dan U8 (`>= 90%`) disetujui.
3. **Bentuk rencana adegan (§5.1):** **(a) `scenePlan.beats[]` di dalam `SceneMotionIntent`** (satu pintu `universal_motion.orchestrate`).
4. **Alias token lama (§5.2):** diterima secara **eksak** dari berkas data `assets/motion_capability_aliases.json` dan dilaporkan di `normalized[]` (tanpa substring guessing).
5. **Izin migrasi data & skema baru (§5.4–§5.5):** disetujui untuk memigrasikan `PropSpec` / `catalog_meta.json` ke berkas data serta skema `aetheria.style/v1`, `*.prop.json`, `*.set.json`.
