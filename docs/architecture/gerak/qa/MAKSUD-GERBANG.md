# MAKSUD-GERBANG — Prompt 23 (M0 Pra-Registrasi & Baseline)

- **Tanggal:** 2026-12-03
- **Acuan HEAD:** `5391fd2` (baseline kode diukur tanpa modifikasi; memverifikasi selisih sejak `5063458` -> `c218b8e` -> `5391fd2`)
- **Skrip pengukur M0:**
  - [`core/aetheria-rig/examples/p23_m0_baseline.rs`](../../../../core/aetheria-rig/examples/p23_m0_baseline.rs)
  - [`core/aetheria-rig/examples/maksud_eval.rs`](../../../../core/aetheria-rig/examples/maksud_eval.rs)

---

## 1. Pemetaan Tumpang Tindih Roadmap Repo & Visi Final

- **Acuan Visi Final:** [`docs/architecture/final-project/AETHERIA-FINAL-PROJECT-VISION.md`](../../final-project/AETHERIA-FINAL-PROJECT-VISION.md) (§2 "LLM menjelaskan WHAT, Aetheria menentukan HOW", §5 skema interoperabel, §7 loop inspeksi/evaluasi korektif, §8 keterlacakan revisi, §9 audit dulu).
- **Keterkaitan Roadmap Gerak:**

| Butir Prompt 23 | Fase Roadmap Terkait | Kontrak / Keputusan Penyelarasan |
|---|---|---|
| M1.1 Tapak kaki saat berputar (H4) | [`FASE-2-RIG-IK-KONTAK.md`](../FASE-2-RIG-IK-KONTAK.md) | Memakai solver `WorldSkeleton` + `FootIkTarget` yang sudah ada (stateless, tanpa integrator/solver duplikat) |
| M1.3 Target semantik `focusTarget`/`reachProp` (H6) | [`FASE-5-INTERAKSI.md`](../FASE-5-INTERAKSI.md) | Mempertahankan `PropSpec`/`ResolvedProp` sebagai sumber posisi tunggal dan menambah blend halus serta pemisahan target L/R untuk mode `both` |
| M2.1–2.4 Resep data & field `intent` per beat (H2, H7) | [`FASE-9-MOTION-PLANNER.md`](../FASE-9-MOTION-PLANNER.md) | Field beat memakai `intent: [{ recipe, params, startSec? }]` (selaras konsep intent -> validasi runtime `FASE-9` dan penamaan JSON audit `UNIVERSAL-MOTION-JSON-AUDIT.md` di commit `6e599f0^`), dikompilasi ke `ChannelMotionDoc` yang sudah ada |

---

## 2. Verifikasi Ulang Fakta §1 & Pengukuran Baseline M0 (`5391fd2`)

1. **`deny_unknown_fields` (`[TERBUKTI]`):** `0` kemunculan di `core/aetheria-rig/src/*.rs`. Uji `UNKNOWN_KEY_CHECK`: `RigFilmSpec` dengan kunci `"yawTO": 90.0` dan `"bogusControlField": "wave"` ter-parse `Ok(...)` diam-diam dengan `timeline[0].yaw_to = None`.
2. **Dokumen LLM & `bench-k7-channels.mjs` (`[TERBUKTI]`):** `.aetheria/reference/RIG_API.md` kini **`13.265` karakter** (`## 6.` mulai di karakter `7.906`, `## 7.` di `10.641`). `scripts/bench-k7-channels.mjs:109` masih `.slice(0, 8000)`, sehingga LLM hanya menerima **94 karakter** pembuka bagian 6 dan **0 karakter** bagian 7.
3. **Commit `6e599f0` pada `qa_channels.rs` (`[DIBACA]` + `[TERBUKTI]`):** Commit `6e599f0` mengurangi arc pivot kaku di metrik `qaV2` (`qa_channels.rs:233-243`) **hanya untuk penghitungan QA saat spin di tempat**, sedangkan evaluator pose `control_rig.rs:527` tetap memutar kaki `ground_locked` di dunia nyata:

| Kasus Uji H4 (30 fps) | Geseran Dunia Nyata (`WorldSkeleton::solve`) Max / Mean | Dilaporkan `qaV2` |
|---|---|---|
| `turn_inplace_90deg_s_2s` | **`21.23 mm/frame`** (mean `7.04 mm`) | `pass`, `issues=[]` |
| `turn_inplace_180deg_s_2s` | **`42.34 mm/frame`** (mean `14.06 mm`) | `pass`, `issues=[]` |
| `turn_inplace_360deg_s_2s` | **`83.70 mm/frame`** (mean `27.96 mm`) | `warn` *(hanya joint_ang_vel >=720 deg/s, 0 slip reported)* |
| `walk_then_turn_90` | **`20.52 mm/frame`** (mean `5.04 mm`) | `pass`, `issues=[]` |
| `walk_then_turn_180` | **`40.94 mm/frame`** (mean `9.94 mm`) | `pass`, `issues=[]` |
| `t3_double_spin_k7` | **`18.32 mm/frame`** (mean `2.53 mm`) | `pass`, `issues=[]` |
| Baseline jalan lurus (`qa::evaluate_rig_motion_qa`) | **`0.70 mm/frame`**, `contralateralWalkOk=true` | `pass` |

4. **Pegas Preview vs Sekuensial (H5, `[TERBUKTI]`):** Tidak ada berkas `.vrm`/`.glb` tertanam di repo (`core/aetheria-rig/assets` maupun `assets/`); diukur pada rantai pegas sintetis `VrmSpringChain` (2 joint, akselerasi horizontal `0.5..2.0s`, 32 waktu acak `seed=20261203` vs 30 fps sekuensial `VrmSpringRuntime`): **`max_diff = 196.72 mm`**, `mean_diff = 53.90 mm` (`> 1.0 mm`).
5. **Target Semantik Batas Beat (H6, `[TERBUKTI]`):** `focusTarget: "box"` + `reachProp: "box", reachHand: "both"` pada beat `[1.0..2.5s]`:
   - `max_head_jump = 58.40 deg/frame` @ 30 fps (batas H6: `<= 12.0 deg/frame`)
   - `max_hand_jump = 0.2845 m/frame` @ 30 fps (batas H6: `<= 0.15 m/frame`)
   - `reach_both_target_separation = 0.0000 m` (tangan kiri dan kanan dikirim ke titik koordinat persis identik).
6. **Kekayaan `joy_dance` (H7, `[TERBUKTI]`):** `assets/clips/joy_dance.motion.json` (7 key, `0` kanal osilasi) memiliki total panjang lintasan efektor (`Head`, `HandL/R`, `FootL/R`) = **`8.172 m`**. Sebaliknya, hanya subset 2 dari 4 beat (`Beat 1+2`) pada versi prosedural `856c8ee` sudah mencapai **`9.107 m`** dengan osilasi kontinu (`bounce`, `r_tap`, `wag`/`wag_f`/`wag_h`, `pump`, `k_l`/`k_r`).

---

## 3. Tabel Gerbang Pra-Registrasi (H1–H12)

*(Angka bertanda `(*)` ditetapkan di M0 sebelum M1–M3; perubahan hanya dengan persetujuan owner di `STOP-0`.)*

| ID | Gerbang | Ambang Pra-Registrasi | Status Baseline M0 |
|---|---|---|---|
| **H1** | Tanpa regresi | Hash pose identik kecuali perubahan kontrak M1 yang disetujui; `vitest`, `typecheck`, `vite-build`, E2E §3 `2x` lulus | **Lulus**: `K1..K8` (`m2_channel_motion` 5/5), `m1_golden_lock` 2/2, `m3_channel_qa` 2/2, `rig_studio` E2E 2× |
| **H2** | Resep = data | `0` literal id resep/parameter/kanal di Rust non-tes (`rg`); load set alternatif via `from_json_str`; `>= 25` resep jahat ditolak tanpa panic (`<= 4 KiB` `(*)`, `<= 12` track `(*)`, `<= 8` param `(*)`) | **Lulus** (`recipe::tests`: `h2a` 0 literal di `recipe.rs`/`recipe_bind.rs`/`intent_feedback.rs`/`intent_inspect.rs`; `h2b` ok; `h2c` 26/26 ditolak) |
| **H3** | Suite maksud valid | `>= 40` brief (`20 dev` + `20 held-out`, `>= 10` ditulis owner sendiri), `>= 8` kategori, kontra-contoh wajib gagal | **Lulus (dev)**: `20/20 dev` lolos + `20/20` kontra-contoh ditolak (`maksud_eval`); `20 held-out` masih beku/belum dibuka menunggu input owner `STOP-0` |
| **H4** | Kaki saat berputar | Geseran kaki `ground_locked` dunia `<= 3.0 mm/frame (*)` @ 30 fps kecuali frame ganti-tapak tercatat; jalan lurus `<= 0.70 mm` | **Lulus**: `0.26..0.65 mm/frame` (`90/180/360/walk+turn/t3`), jalan lurus `0.70 mm/frame`, `contralateralWalkOk=true` |
| **H5** | Preview = render | Selisih ujung pegas 32 waktu acak vs 30 fps berurutan `<= 1.0 mm (*)` | **Lulus** (rantai sintetis 32 acak vs 30 fps = **`0.00 mm`** max/mean) |
| **H6** | Target semantik mulus | `Neck/Head` `<= 12.0 deg/frame (*)`, target tangan `<= 0.15 m/frame (*)` @ 30 fps; `both` pisah `>= 0.08 m (*)` | **Lulus**: `11.85 deg/frame`, `0.0702 m/frame`, pisah `0.2800 m` |
| **H7** | Kompilasi & kekayaan | Deterministik; invarian waktu `<= 1e-5`; tipikal `intent <= 300 B (*)`, beat `<= 1 KiB (*)`; lintasan `joy_dance >= 0.8x` `856c8ee` & kanal berosilasi `>=` lama | **Lulus**: `max_intent_bytes=68 B`, `max_beat_bytes=162 B`; `joy_dance` (`3034 B`, `10` kanal osc, lintasan 6s **`23.151 m`**) |
| **H8** | Pembaca toleran aman | `>= 25` kunci tak dikenal (`100%` terlapor, `didYouMean` top-1 `>= 90%`); `0` pelipatan identitas diam-diam; hash berkas tak berubah | **Lulus**: `28/28` (`100.0%`) terlapor across 10 struct, `didYouMean` top-1 `28/28 (100.0%)`; `21/21` typo identitas `[PERIKSA]`; hash file utuh |
| **H9** | Proksi putaran-2 | `>= 40` mutan (`>= 8` kelas); penerapan mekanis patch teratas lolos brief asal `>= 90% (*)` pada mutan bersaran | **Lulus**: `45` mutan (`9` kelas), `45/45 (100.0%)` valid setelah patch RFC 6902 + kelas tanpa saran (`5/5 MISSING_REQUIRED`) jujur terlapor |
| **H10** | Ringan & setara | `RIG_API.md <= 16 KiB`, mulai cepat maksud `<= 2 KiB` di awal; `describe {topic} <= 2 KiB`; `digest <= 1.5 KiB (*)`; `qa <= 4 KiB (*)`; tanpa `slice(0, 8000)` | **Lulus**: `RIG_API.md` `14282 B` (intro `<= 2 KiB`, `8/8` contoh lolos validator); topik `216..1031 B`; `bench-k7-channels.mjs` utuh tanpa `slice` |
| **H11** | Live `pass@2` (M4) | Hanya dengan izin eksplisit `GO M4 <anggaran>` | **Belum dijalankan** *(menunggu izin eksplisit `GO M4 <anggaran>`)* |
| **H12** | Kebersihan | `Cargo.lock` tetap; berkas baru `<= ~500` baris; hunk tercatat | **Lulus**: `Cargo.lock` tetap; berkas baru `262..472` baris; `renderer.rs` / `benchmarks` tak tersentuh |

---

## 4. Protokol M4 (Live LLM Evaluation — Pra-Registrasi)

1. **Definisi putaran:** Maksimal **2 putaran per brief** pada urutan teracak tetap (`seed`). Putaran 1: LLM hanya menerima [`RIG_API.md`](../../../../.aetheria/reference/RIG_API.md) utuh + kalimat brief + `describe` topik relevan (tanpa `timeline` referensi). Putaran 2 (bila gagal di putaran 1): LLM menerima respons mesin penuh (`digest`, `normalized[]`, `suggestions[]`, `[PERIKSA]`, `qaV2`).
2. **Kriteria lulus:** Dokumen hasil valid di parser/validator engine **dan** lolos seluruh `assert[]` pada [`maksud_eval.rs`](../../../../core/aetheria-rig/examples/maksud_eval.rs) (`WorldSkeleton::solve` 30 fps) — bukan sekadar lolos kompilasi.
3. **Catatan Statistik (`STOP-0` Choice):** Pada `N = 40`, `36/40 (90%)` memiliki interval Wilson 95% **`[0.769, 0.960]`**; `38/40` memiliki `[0.835, 0.986]`. Di `STOP-0`, owner memilih melaporkan **(a)** target titik `>= 90%` beserta interval Wilson 95%-nya pada `N=40`, atau **(b)** memperbesar `N`.
4. **Pencatatan:** Catat `pass@1`, `pass@2` + interval Wilson, `prompt_tokens`, `completion_tokens`, ukuran byte dokumen JSON, klasifikasi error tanpa saran, serta penilaian buta owner (`"sesuai yang saya minta? ya/tidak"` pada `>= 20` sampel acak).

---

## 5. Checklist `STOP-0` (Menunggu Keputusan Owner)

1. Setujui / sunting 20 brief `dev` (`maksud_suite/dev-*.json`), toleransi numerik, dan ambang `(*)`.
2. Tulis **minimal 10 brief `held-out`** (`held-001`..`held-010`) dengan kalimat owner sendiri sebelum SHA-256 `held-out` dibekukan.
3. Pilih kebijakan evaluasi angka M4: **(a)** `N=40` + interval Wilson 95%, atau **(b)** tambah `N`.
4. Konfirmasi urutan milestone: **M1 dulu (mesin benar)** lalu **M2 (`intent`/resep)**, atau sebaliknya (`GO M1` / `GO M2`).
