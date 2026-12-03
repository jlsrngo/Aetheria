# Audit Dokumentasi vs Kode vs Referensi Upstream (2026-12-03)

- **Status:** audit bukti historis (`607e2af` mid-flight); **diperbarui sebagian oleh commit [`d5fb992`](../../core/aetheria-engine/tests/final_project_e2e.rs) dan [`1682bb8`](COMPLETION-PLAN-100.md)** serta dilacak aktif di [`AUTONOMOUS-BACKLOG.md`](../agents/AUTONOMOUS-BACKLOG.md).
- **Baseline saat ditulis:** `607e2af` + working tree dirty; perubahan Final Project + Prompt 24 K1-K2 telah di-commit ke `main` pada `d5fb992` beserta verifikasi `vitest` (154), `typecheck`, `vite build`, dan Playwright Studio (7 passed).
- **Rencana penutupan:** [`COMPLETION-PLAN-100.md`](COMPLETION-PLAN-100.md) & [`AUTONOMOUS-BACKLOG.md`](../agents/AUTONOMOUS-BACKLOG.md).
- **Metode:** baca dokumen, baca kode lokal, ambil source upstream pada commit terpin, jalankan test terarah.
- **Definisi status:**
  - **LULUS** = referensi upstream diperiksa, perilaku lokal setara 100% untuk klaim yang diuji, dan test lulus.
  - **LULUS TERBATAS** = fungsi lokal terbukti jalan, tetapi paritas 100% terhadap upstream tidak terbukti / sengaja subset.
  - **TERBLOKIR** = butuh aset, keputusan owner, izin biaya, atau lingkungan.
  - **BELUM DIVERIFIKASI** = belum ada bukti yang cukup.

Tidak ada adaptasi eksternal di repo ini yang dinyatakan **LULUS paritas 100%**. Semua adaptasi berlabel clean-room dan/atau subset by design.

---

## 0. Jawaban singkat: apakah semua isi docs sudah diimplementasikan?

**Tidak.** Folder `docs/` mencampur aturan kerja, roadmap/proposal, audit riset, dan laporan implementasi. Status per kelompok:

| Kelompok dokumen | Jenis | Status implementasi |
|---|---|---|
| `docs/agents/` | Aturan kerja | Bukan fitur; tidak relevan |
| `docs/legal/` | Lisensi/atribusi | Bukan fitur; tidak relevan |
| `docs/architecture/chickxel-extension/` | Blueprint + fase + laporan | Implementation report klaim Fase 0–8 selesai (`3278461`); belum diaudit ulang per pilar di `HEAD` |
| `docs/architecture/final-project/` | Visi + fase + laporan baru | Backend Fase 0–7 test lulus; frontend/vitest/E2E belum diverifikasi |
| `docs/architecture/gerak/` | Roadmap Fase 0–11 + gate P23 | Sebagian; M0–M3 offline selesai, M4/held-out terblokir owner |
| `docs/architecture/karakter/` | Gerbang P24 | Sebagian; offline/sintetis selesai, karakter nyata terblokir aset |
| `docs/architecture/raster-360/` | Riset + laporan implementasi | Report klaim P0–P3 selesai; belum diaudit ulang |
| `docs/architecture/modly-adaptation/` | Audit + roadmap | Fase 0–5, 7 selesai; Fase 6 sengaja ditunda |
| `docs/references/spine-runtimes/` | Riset + laporan adopsi | P0–P3 subset clean-room ada; bukan paritas penuh Spine |
| `docs/references/agent-asset-pipelines/` | Audit + laporan | Report klaim P0–P2 selesai; belum diaudit ulang |
| `docs/references/motion2mixamorig/` | Audit adopsi | Sebagian; selaras konsep, parameter berbeda |

Jadi "semua docs" **belum** berarti "semua fitur selesai". Banyak dokumen berstatus roadmap/proposal dan tidak boleh dibaca sebagai bukti implementasi.

---

## 1. Hasil test yang dijalankan

| Perintah | Hasil |
|---|---|
| `cargo test -p aetheria-rig --lib` | **Lulus**, 167 passed, 0 failed |
| `cargo test -p aetheria-rig --lib animation_state` | **Lulus**, 3 passed |
| `cargo test -p aetheria-rig --test p24_character_pipeline` | **Lulus**, 3 passed |
| `cargo test -p aetheria-engine --lib tool::rig_blueprint_cmds::tests::sheet_ingest_and_multiview_compare_e2e_twice_and_failure_paths` | **Lulus**, 1 passed |
| `cargo test -p aetheria-engine --lib tool::mesh_process::tests::mesh_process_writes_new_glb_and_rejects_overwrite_or_traversal` | **Lulus**, 1 passed |
| `cargo test -p aetheria-engine --lib film_project` | **Lulus**, 3 passed |
| `cargo test -p aetheria-engine --lib film_continuity` | **Lulus**, 1 passed |
| `cargo test -p aetheria-engine --lib cloud_manager` | **Lulus**, 4 passed |
| `cargo test -p aetheria-engine --lib film_timeline_ops` | **Lulus**, 1 passed |
| `cargo test -p aetheria-engine --lib render_cache` | **Lulus**, 2 passed |
| `cargo test -p aetheria-engine --lib film_qc` | **Lulus**, 1 passed |
| `cargo test -p aetheria-engine --test final_project_e2e` | **Lulus**, 1 passed |

Catatan: `cargo test -p aetheria-engine --lib ...` sebelumnya dilaporkan gagal di [`modly-adaptation/README.md`](../architecture/modly-adaptation/README.md) baris 48 (IoU 0.96 vs 0.927). Pada baseline ini test tersebut **lulus**; klaim README tersebut **stale**.

Belum dijalankan: `cargo check --workspace --tests`, seluruh 447 test `aetheria-engine`, `npm run test:fast`, `vitest`, `typecheck`, Playwright E2E, render GPU nyata, M4 live LLM.

---

## 2. Perbandingan dengan source upstream

### 2.1 Modly (`ac9baa5068332c125b2a9cd3fc565ece967ad337`)

Source diperiksa:
- `api/services/mesh_ops/registry.py`
- `api/services/mesh_ops/types.py`

Temuan:
- Upstream memakai registry generik: `MeshOpsRegistry` dengan `id`, schema parameter, default/clamp, `destructive`, `undoable`, `category`, dan eksposur agent (`AgentTool`).
- Lokal `core/aetheria-engine/src/tool/mesh_process.rs` **bukan registry generik**. Ini satu tool deterministik dengan allowlist modifier, menolak skin/animasi/material/UV, menolak overwrite/traversal, dan menulis GLB geometry-only.
- Ini **subset by design**, sesuai pemetaan. Bukan paritas 100% dan tidak boleh disebut setara Modly.
- Fungsi lokal terbukti jalan lewat test di atas.

**Status: LULUS TERBATAS** (fungsi terbukti; paritas registry penuh tidak diklaim).

### 2.2 Motion2MixamoRig (`main` tree `f05a718188026b06e7ee64b47bab077970444b19`)

Source diperiksa:
- `motion2mixamorig/mixamo/retarget.py`
- `motion2mixamorig/mixamo/foot_lock.py`
- `motion2mixamorig/mixamo/tpose_calibration.py`
- `motion2mixamorig/stabilize_kp2d.py`

| Area | Upstream | Lokal | Status |
|---|---|---|---|
| Foot lock | Hysteresis pada **confidence** kontak tumit/bola, `ENTER_CONF=0.8`, `EXIT_CONF=0.5`, `MIN_CONTACT_S=0.1`, `BLEND_S=0.15`, Dykstra 2-ball | `bvh_retarget.rs`: hysteresis pada **tinggi/kecepatan**, `clean_stance_mask` min-run `0.08s`, blend `0.14s`, Dykstra 2-ball 24 iterasi, dukungan `ToeL/ToeR` | **LULUS TERBATAS**: algoritma konsep selaras, parameter dan modalitas input berbeda |
| Hip reach | `hip_reach_delta` Dykstra + closed-form equal shortfall | `hip_reach_delta_two_balls` struktur hampir identik (closed-form + Dykstra 24 iterasi) | **LULUS TERBATAS**: belum ada uji paritas lintas-bahasa terhadap fixture upstream |
| Anatomical axes / kiralitas | `B_rig @ B_skel.T`, flag `det < 0`, skor chest+toe | `measure_model_anatomical_axes`: `det < 0`, forward dari toe saja; `measure_retarget_alignment`: `det` alignment + `facingYawDeltaDeg` | **LULUS TERBATAS**: output berbeda; skor chest tidak diimplementasikan |
| Finger mapping + quaternion continuity | `hand_retarget.py` + `continue_quaternion` | `canonical_finger_key` + penjagaan hemisfer quaternion | **BELUM DIVERIFIKASI**: tidak ada test paritas terhadap daftar jari upstream |
| Stabilisasi L/R 2D | `stabilize_coco17`, `MIN_TURN_FRAMES=10`, narrow `0.45 * median` clamp 40–80 px, swap COCO-17 penuh | `stabilize_lr_swaps`, `min_turn_frames=4`, narrow `0.35 * median` clamp `0.03w..0.14w`, swap 5 pasang marker | **LULUS TERBATAS**: konsep sama, konstanta dan cakupan sendi berbeda |

Tidak ada klaim 100% sama. Yang terbukti: 167 test crate `aetheria-rig` lulus, termasuk modul retarget yang disentuh.

### 2.3 Spine Runtimes (`4.2`, `spine-ts/spine-core/src/AnimationState.ts`)

Source diperiksa: `AnimationState.ts` (lisensi custom Esoteric, bukan open source).

Lokal `core/aetheria-rig/src/animation_state.rs` mengimplementasikan subset clean-room:
- Ada: multi-track, queue, crossfade satu level (`mix_from`), additive, hold-last, event lintas-clip, slot attachment, draw order, deform timeline, `scrub` deterministik.
- Tidak ada / belum setara: rantai `mixingFrom` lebih dari satu, `holdPrevious`/`HOLD_MIX`, `eventThreshold`, `alphaAttachmentThreshold`, `mixAttachmentThreshold`, `mixDrawOrderThreshold`, `reverse`, `shortestRotation`, listener `start/interrupt/end/dispose/complete/event`, `trackEnd`, `mixBlend setup/first`.

Klaim gap P0 di [`SPINE-RUNTIMES-MOTION-ADOPTION.md`](../references/spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md) baris 422 ("Belum ada clip track, queue, mix duration, hold") **stale**: subset tersebut sudah ada dan test `animation_state` lulus.

**Status: LULUS TERBATAS** (subset berfungsi; bukan paritas penuh Spine).

### 2.4 Chickxel (`7e6afe5b449876223a17902c55ec4ea047604cc5`)

Source referensi dapat diakses (contoh: `src/Chickxel.App/Ai/PixelTools.cs`). `CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md` menyatakan Pilar 9–16 (Fase 0–8) selesai di commit `3278461` dan gate penuh lulus saat itu. `CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md` adalah snapshot historis yang sudah superseded. Audit ulang independen terhadap `HEAD` **tidak dilakukan** di laporan ini.

**Status: LULUS TERBATAS** (klaim implementasi + test historis ada; belum diverifikasi ulang per pilar di `HEAD`).

### 2.5 Final Project (Fase 0–7)

Dokumen `FINAL-PROJECT-AUDIT-GAP.md` dan `FINAL-PROJECT-IMPLEMENTATION-REPORT.md` adalah berkas **untracked** yang baru muncul di working tree. Keduanya mengklaim Fase 0–7 sudah diimplementasikan.

Yang berhasil diverifikasi: seluruh test cargo yang dikutip laporan tersebut **lulus** (film_project 3, film_continuity 1, cloud_manager 4, film_timeline_ops 1, render_cache 2, film_qc 1, final_project_e2e 1) dan semua file kunci yang dikutip ada di disk.

Yang belum diverifikasi: test frontend `vitest` (`sceneAudioUtils`, `filmTimelineOps`), `typecheck`, Playwright/FFmpeg nyata, dan integrasi 4-bus audio end-to-end.

**Status: LULUS TERBATAS** (backend Rust terbukti; frontend/E2E belum).

---

## 3. Sisa pekerjaan Prompt 23 & 24 (pemetaan kode)

### Prompt 23 — `MAKSUD-GERBANG`

| Item | Bukti kode/berkas | Status |
|---|---|---|
| H3 held-out owner-authored | `docs/architecture/gerak/qa/maksud_suite/held-001..010.json` masih `"brief": "DIISI_OWNER_DI_STOP_0"`; SHA belum dibekukan (`MAKSUD-SUITE.md:38`) | **TERBLOKIR** |
| Sanity tulisan tangan | hanya 4 dari 20 `dev-*.handwritten.json` | **TERBLOKIR** (opsional) |
| Lembar buta owner ≥20 sampel | belum dibuat | **TERBLOKIR** |
| H11 M4 live `pass@2` | tidak ada eksekusi live; butuh `GO M4 <anggaran>` | **TERBLOKIR** |

### Prompt 24 — `TEMPLATE-GERBANG`

| Item | Bukti kode/berkas | Status |
|---|---|---|
| STOP-0 lembar nyata | `scratch/refs/` tidak ada (`Test-Path` = false) | **TERBLOKIR** |
| Pengukuran lembar nyata + `<id>-GERBANG.md` | menunggu lembar | **TERBLOKIR** |
| M2 blueprint karakter nyata + loop 5 yaw | menunggu lembar + STOP-0 | **TERBLOKIR** |
| M3 ekspresi/prop/pose nyata/film 360° | infrastruktur ada; aset nyata belum | **TERBLOKIR** |
| T11 M4 live blueprint | butuh izin biaya | **TERBLOKIR** |
| T1–T5, T7–T10 offline sintetis | `p24_character_pipeline` 3/3 lulus | **LULUS TERBATAS** (sintetis, bukan karakter nyata) |

### Perbaikan working tree yang sudah terbukti

| Perubahan | Bukti |
|---|---|
| `sculpt25d.rs` `rest_chain_world_points` panjang rantai | test `rest_chain_world_points_matches_exact_chain_length_across_multiple_segments` lulus |
| `character_blueprint.rs` `tube_lathe` pada tulang standar + `offset`/`rotDeg` | test `blueprint_supports_standard_bone_tube_lathe_and_attach_offset_rot_deg` lulus |
| `PROMPT-23-24-REMAINING.md` §3 diperbarui | dokumen konsisten dengan kode |

Perubahan ini **belum di-commit**.

---

## 4. Konflik dokumentasi vs kode (harus diperbaiki)

1. **`docs/architecture/karakter/TEMPLATE-GERBANG.md:24-26`**
   - Masih menyatakan `tube_lathe` pada `ThighL` = `COMPILE_ERR`, dan `offset`/`rotDeg` tidak ada serta diabaikan diam-diam.
   - Kode sekarang mendukung keduanya dan test lulus.
   - Baris 26 dan checklist STOP-0 poin 6 menjadi usang.

2. **`docs/architecture/modly-adaptation/README.md:48`**
   - Menyatakan test `sheet_ingest...` gagal (0.96 vs 0.927).
   - Pada baseline ini test tersebut lulus (1 passed).

3. **`docs/references/spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md:422`**
   - Menyatakan belum ada clip track, queue, mix duration, hold.
   - `animation_state.rs` sudah menyediakan subset tersebut dan test lulus.

4. **`docs/architecture/karakter/PROMPT-23-24-REMAINING.md:9`**
   - Menyatakan seluruh kode offline sudah terimplementasi dan ter-push.
   - Kode §3 sudah ada, tetapi perubahan masih **dirty/working tree**, belum ter-push.

5. **`docs/architecture/final-project/README.md`**
   - Masih menyatakan `FINAL-PROJECT-AUDIT-GAP.md` "belum dibuat" dan Fase 1–7 masih roadmap.
   - Faktanya `FINAL-PROJECT-AUDIT-GAP.md` dan `FINAL-PROJECT-IMPLEMENTATION-REPORT.md` sudah ada (untracked) dan test backend terkait lulus.

6. **Dua dokumen final-project baru belum di-commit**
   - `FINAL-PROJECT-AUDIT-GAP.md` dan `FINAL-PROJECT-IMPLEMENTATION-REPORT.md` berstatus `??` (untracked).

---

## 5. Dokumentasi lain yang masih menyatakan gap

- `docs/architecture/final-project/README.md`: status usang; lihat §4 poin 5.
- `docs/architecture/chickxel-extension/CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`: snapshot historis; implementation report menyatakan Pilar 9–16 selesai di `3278461`, tetapi belum di-audit ulang di `HEAD`.
- `docs/architecture/raster-360/CHARACTER-SHEET-TO-ANIMATABLE-3D.md`: daftar "belum ada" historis; implementation report P0–P3 mengklaim sudah diimplementasikan. Audit ulang tidak dilakukan di laporan ini.
- `docs/references/spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md`: P0 state playback sudah ada sebagai subset; daftar "belum ada" di tabel lama tidak lagi akurat untuk clip track/queue/mix/hold.

---

## 6. Yang tidak boleh dinyatakan lulus

- Paritas 100% dengan Modly, Spine, Motion2MixamoRig, atau Chickxel.
- Kualitas karakter nyata Prompt 24 (T6/T8 nyata) tanpa `scratch/refs/<id>-sheet.png`.
- M4 live LLM tanpa izin `GO M4`.
- Final Project Fase 0–7 sebagai selesai penuh tanpa `vitest`, `typecheck`, dan E2E film/FFmpeg.
- Chickxel Pilar 9–16 sebagai terverifikasi di `HEAD` hanya dari laporan historis `3278461`.
- Kesiapan rilis penuh tanpa `cargo check --workspace --tests`, test workspace lengkap, `vitest`, `typecheck`, dan E2E Playwright.

---

## 7. Tindakan berikutnya

1. Perbaiki tiga konflik dokumentasi di §4.
2. Commit perubahan `sculpt25d.rs` + `character_blueprint.rs` + `PROMPT-23-24-REMAINING.md` sebagai satu commit terpisah dengan test regresi.
3. Jalankan `cargo check --workspace --tests` lalu gate penuh di tree beku.
4. Minta owner menyediakan `scratch/refs/<id>-sheet.png` dan keputusan `STOP-0` untuk membuka M2/M3 nyata.
5. Minta owner menulis ≥10 brief held-out dan menyetujui keputusan M4.
