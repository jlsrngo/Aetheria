# Audit Mendalam: Docs vs Implementasi vs Referensi Upstream

> **Tanggal:** 2026-12-04
> **Baseline kode yang diaudit:** `ff3a0fa` (source identik dengan `1828cae`; `ff3a0fa` hanya menambah berkas test/docs Prompt 25)
> **Metode:** membaca dokumen sebagai *klaim*, lalu memverifikasi ke source, test, dan (untuk paritas) source upstream di GitHub pada commit yang dipin dokumen.
> **Sifat audit:** read-only terhadap kode. Satu-satunya berkas yang ditulis adalah laporan ini.

---

## 0. Peringatan Baseline (penting)

Saat audit ini ditutup, working tree **tidak bersih** dan sedang diedit proses lain. Snapshot pada 09:03 (daftar bisa bertambah selama proses lain berjalan):

```text
 M .aetheria/reference/RIG_API.md
 M core/aetheria-engine/src/studio/feature_selector.rs   (mtime 09:02:54)
 M core/aetheria-engine/src/studio/motion_registry.rs   (mtime 09:00:29)
 M core/aetheria-engine/src/tool/rig_studio.rs          (mtime 09:00:40)
 M core/aetheria-engine/src/studio/motion_orchestrator.rs (muncul setelah snapshot)
?? core/aetheria-engine/assets/motion_capability_aliases.json
```

Perubahan tersebut tampak seperti implementasi perbaikan Prompt 25 (penggantian substring matching dengan alias data-driven). Karena tree bergerak, **audit ini menilai commit `ff3a0fa`, bukan isi working tree**. Semua temuan di bawah harus dibaca sebagai “perilaku pada commit yang di-commit”, bukan “kondisi working tree 09:03”.

Konsekuensi:
- `cargo test` tidak dijalankan ulang pada working tree yang sedang diedit (bisa menabrak build agent lain dan hasilnya bukan baseline).
- Hasil uji yang dikutip di §5 adalah hasil yang benar-benar diamati pada sesi audit ini atau yang tercatat di dokumen; item yang tidak terkonfirmasi diberi label eksplisit.

---

## 1. Putusan Eksekutif

**Tidak, seluruh isi `docs/` belum selesai diimplementasikan.**

Berdasarkan aturan repo sendiri ([`COMPLETION-PLAN-100.md`](../architecture/COMPLETION-PLAN-100.md) §0), status maksimum yang jujur adalah:

> **Selesai sebagian** — backend banyak yang nyata dan teruji, tetapi (a) beberapa workstream belum dijalankan, (b) ada defect fungsional yang membuat klaim “terverifikasi” terlalu kuat, dan (c) gate penuh `DEFINITION-OF-DONE.md` tidak hijau.

Tiga kesimpulan utama:

1. **Banyak implementasi nyata, bukan vaporware.** Registry motion, orkestrator, XPBD/cloth, raster vectorize/turnaround, asset manifest, film project backend, transaksi agent, dan registry skill memang ada dan punya test.
2. **Namun beberapa klaim “Selesai/Terverifikasi” menutupi sambungan yang belum benar-benar dipakai.** Contoh paling jelas: `engine.physics_rapier` dipilih orkestrator, `extensions.physics` diisi di dokumen motion, tetapi `universal_motion_to_rig_film` membuang extension itu dan menghasilkan `RigFilmSpec.physics = None`, `physics_bake = None`.
3. **Test integrasi 8 skenario lulus, tetapi tidak membuktikan pipeline terpadu.** Beberapa skenario menguji subsistem secara terpisah (Rapier dipanggil langsung, cloth disimulasikan langsung, lip-sync dianalisis langsung), bukan memverifikasi output orkestrator benar-benar membawa dan mengeksekusi subsistem tersebut.

---

## 2. Status per Kelompok Dokumen

Legenda: **Implemented** = kode + test nyata ada; **Limited** = berfungsi tetapi subset/paritas tidak terbukti; **Partial** = sebagian fase ada, sebagian belum; **Blocked** = butuh aksi owner; **Stale** = klaim bertentangan dengan kode/HEAD.

| Dokumen / Area | Klaim Dokumen | Kondisi Nyata di `ff3a0fa` | Status |
|---|---|---|---|
| `docs/README.md` | Indeks; unified-motion “desain” | Sebagian besar tautan benar; baris 14 masih menyebut unified-motion sebagai desain padahal kode + backlog sudah “DONE” | **Stale (ringan)** |
| `agents/AUTONOMOUS-BACKLOG.md` | Loop `done`, T014 `DONE` | Baseline ditulis `1682bb8`; HEAD `ff3a0fa`. T014 `DONE` padahal catatannya sendiri memuat 4 gate gagal | **Stale / overclaim** |
| `agents/DEFINITION-OF-DONE.md` | Gate wajib | Aturan benar; gate saat ini tidak hijau (`test:parity` 45/58, `test:harness`, `skills:test`, visual regression intermiten) | **Acuan valid, gate gagal** |
| `architecture/COMPLETION-PLAN-100.md` | Rencana menuju 100% | Workstream B–G masih `[ ]`; §0 sendiri menyatakan tanpa 6 poin status maksimum “Selesai sebagian” | **Rencana jujur, belum tuntas** |
| `architecture/ADR-UPSTREAM-PARITY.md` | Semua upstream punya status final | Keputusan ada, tetapi tautan `raster-360/README.md` rusak; beberapa “Implemented” adalah subset by design | **Implemented (keputusan), link rusak** |
| `architecture/UNIFIED-MOTION-ORCHESTRATION.md` | “belum diimplementasikan ke kode” | Kode registry/selector/orchestrator/coordinator ada dan test lulus | **Stale (kontradiktif)** |
| `architecture/unified-motion/README.md` | Fase 1–6 “Selesai” | Fase 1–5 ada; Fase 6 test ada tetapi decoupled; wiring extension→RigFilmSpec bolong | **Limited / overclaim** |
| `audit/UNIFIED-MOTION-IMPLEMENTATION-REPORT.md` | “Implemented Fase 0–6 Terverifikasi Nyata” | Mengakui `motion_adapter` “extensions default None”, tetapi tetap menyimpulkan implemented penuh | **Limited / overclaim** |
| `architecture/final-project/` | “Seluruh fase … telah diimplementasikan”; E2E 14 poin | Backend Rust + 2 integration test lulus; frontend/Playwright/audio-4-bus E2E tidak dijalankan (Workstream B `[ ]`) | **Partial (backend Implemented, frontend unverified)** |
| `architecture/chickxel-extension/` | Pilar 9–16 “Selesai & teruji” | Modul dan test integrasi ada; evaluasi visual masih bisa `Pass` dengan kriteria vision `passed=None`; live E2E bergantung kuota provider | **Limited** |
| `architecture/gerak/` (Fase 0–11) | Mayoritas fase terimplementasi | Banyak modul + test ada; Prompt 23 M4/held-out dan Prompt 24 aset nyata **Blocked owner** | **Implemented-Limited + Blocked** |
| `architecture/raster-360/` | F0–F3 / P0–P3 implemented | `raster_vectorize`, `turnaround_bake`, `visual_hull`, `sheet_split`, `auto_rig_hull`, `cutout_rig` ada; test memakai fixture sintetis; sidecar AI opsional | **Limited (synthetic)** |
| `architecture/motion-engine/` | Fase 0–1 Implemented | Audit + `motion_registry.rs` (3 test lulus); fase lanjut masih rencana | **Implemented (Fase 0–1)** |
| `architecture/asset-engine/` | Fase 0–1 Implemented | `asset_ops.rs` + 2 test; fase 2–6 masih roadmap | **Limited (Fase 0–1)** |
| `references/spine-runtimes/` | Clean-room P0–P3 | `animation_state.rs`, constraints, skin25d ada; 28 test (`--features spine-importer`) dilaporkan lulus; bukan paritas penuh | **Limited (subset)** |
| `references/agent-asset-pipelines/` | P0–P2 Implemented | `asset_manifest`, `sheet_split`, `cutout_assist`, `motion_qa`, `job_ledger` ada; P3 reskin tidak dikerjakan | **Implemented (P0–P2)** |
| `references/motion2mixamorig/` | Audit + adopsi algoritmik | Foot-lock hysteresis tinggi/kecepatan + Dykstra; label `LULUS TERBATAS` sudah benar | **Limited (jujur)** |
| `references/mesh-avatar-chiffon/` | Riset + integrasi | XPBD/cloth ditambahkan + test; sebagian riset tetap referensi | **Limited** |
| `architecture/modly-adaptation/` | Fase 0–5, 7 implemented | `mesh_process` MVP + boundary + plan executor; registry dinamis/Fase 6 ditunda | **Limited (subset by design)** |
| `architecture/karakter/` | Infra M0–M3 selesai | Infrastruktur + test sintetis ada; aset nyata `scratch/refs/<id>-sheet.png` dan `STOP-0` belum | **Blocked (owner)** |
| `legal/` | Lisensi & atribusi | Dokumen teks; tidak ada runtime untuk diuji | **N/A (dokumen)** |

**Angka:** 109 berkas Markdown. Tidak ada satu area pun yang dapat disebut **paritas upstream 100%**; semua adaptasi eksternal adalah clean-room subset atau terbatas.

---

## 3. Verifikasi “Kriteria Lulus” yang Eksplisit

### 3.1 `COMPLETION-PLAN-100.md` §0 — enam syarat 100%

| # | Syarat | Hasil | Bukti |
|---|---|---|---|
| 1 | Setiap dokumen diklasifikasikan Implemented/Deferred/Blocked | **Sebagian** | Masih ada dokumen kontradiktif (`UNIFIED-MOTION-ORCHESTRATION.md` vs index) |
| 2 | Setiap item Implemented punya test nyata di HEAD | **Sebagian** | Beberapa laporan mengandalkan test historis (`3278461`), bukan HEAD |
| 3 | Setiap Deferred punya alasan + persetujuan owner | **Sebagian** | ADR menandai *Proposed Deferred* tanpa persetujuan tertulis owner |
| 4 | Setiap Blocked punya daftar input owner | **Ya** | T012/T013 dan `PROMPT-23-24-REMAINING.md` memuat daftar konkret |
| 5 | Tidak ada klaim bertentangan dengan kode | **Tidak** | Lihat §6 (kontradiksi unified-motion, T014) |
| 6 | Gate penuh `DEFINITION-OF-DONE.md` lulus di tree beku | **Tidak** | `test:parity` 45/58, `test:harness`, `skills:test`, visual regression intermiten |

→ Sesuai aturan dokumen itu sendiri: **maksimum “Selesai sebagian”**.

### 3.2 `DEFINITION-OF-DONE.md` — empat gate

| Gate | Hasil |
|---|---|
| 1. Statis & unit (`typecheck`, `build`, `vitest`, `skills:test`) | **Gagal** di `skills:test` (0 `mg-*` ditarik); sisanya dilaporkan lulus |
| 2. Bersyarat Rust (`cargo check --workspace --tests`, `cargo test --workspace`) | **Dilaporkan lulus** pada T014, tetapi tidak dijalankan ulang di audit ini karena tree bergerak |
| 3. E2E per area | **Tidak lengkap** — frontend film pipeline (Workstream B) belum; live LLM Chickxel terblokir kuota |
| 4. Kebersihan diff | **Tidak** — `git status` tidak bersih (5 path) |

### 3.3 Final Project Fase 7 “E2E 14 poin”

`final_project_e2e.rs` benar-benar menjalankan alur mini-film di Rust: schema → timeline ops → render cache → continuity → QC 4-level → HTTP roundtrip. Itu **integration test backend yang kuat**, tetapi:
- bukan E2E UI/Playwright;
- tidak membuktikan audio 4-bus nyata, FFmpeg render MP4 nyata, atau operator UI;
- Workstream B di `COMPLETION-PLAN-100.md` masih `[ ]`.

Maka klaim “seluruh fase telah diimplementasikan” benar untuk **backend**, tidak benar untuk **produk end-to-end**.

### 3.4 Unified Motion Fase 1–6

| Fase | Kriteria | Hasil |
|---|---|---|
| 1 Registry | 12 descriptor + resolusi DAG + test | **Lulus** (`motion_registry` 3/3) |
| 2 Extensions + Coordinator | kontrak tervalidasi + arbitrase | **Lulus** (`aetheria-motion` 17 test) |
| 3 Feature Selector | Required/Optional/Irrelevant/Unavailable | **Lulus sempit** (4 test), tetapi logika substring salah (§4) |
| 4 Orchestrator | output `UniversalMotionDoc` + adapters | **Sebagian** — output ada, tetapi konsumen rigid body membuang extension |
| 5 Preview/Timeline/QC | `selected_engines` + hash + QC conflict | **Sebagian** — hash dan QC membaca field, tetapi tidak menjamin eksekusi |
| 6 8 skenario | “tanpa mock” | **Lulus 8/8**, tetapi beberapa skenario menguji subsistem terpisah (§5) |

### 3.5 Chickxel Pilar 9–16

Klaim “Selesai & teruji” didukung oleh test integrasi dan modul nyata, **kecuali** penilaian visual: `visual_eval.rs` masih memberi `Pass` ketika sebagian kriteria vision tidak terukur (`passed=None`) selama `visionAvailable=true` dan skor terukur lain di atas ambang. Artinya “verdict pass” belum tentu berarti semua kriteria visual dinilai.

---

## 4. Defect yang Terkonfirmasi (file + baris pada `ff3a0fa`)

| ID | Defect | Bukti kode | Dampak |
|---|---|---|---|
| **D1** | Pemilihan fitur memakai substring, bukan token | `feature_selector.rs:107–116` (`summary.contains(n)`, `low.contains(n)`) | “island” → `Locomotion`; “panik”/“panci” → `CameraTracking` (“pan”); “jalan raya” → `Locomotion`; “waterfall” → `BallisticTrajectory`/`RigidBodyPhysics` (“fall”) |
| **D2** | Miss tanpa sinyal `unsupported` | `feature_selector.rs:369` fallback hanya jika `!unavailable_requests.is_empty()`; `:378` `selected_engines = Vec::new()` bila caps kosong | “naga terbang”, “menari balet”, “berenang” dapat menghasilkan rencana kosong tanpa `[PERIKSA]`/unsupported |
| **D3** | Orkestrator mengarang adegan | `motion_orchestrator.rs:185,200` `preset: Some("aria")`; `:187` posisi `idx*1.4-0.5`; `:202` aktor kedua `[0,0,0]`; `:266–268` kamera `[0,1.45,3.6]` fov `38`; `:295` timeline satu jendela `[0,duration]` | Aktor, kamera, dan timing tidak berasal dari intent; hasil terlihat generik |
| **D4** | Fisika dipilih tetapi tidak pernah dibakar ke `RigFilmSpec` | `motion_adapter.rs:447–460` membangun `RigFilmSpec { ..Default::default() }` dan tidak pernah membaca `doc.extensions.*`; adapter arah sebaliknya juga menulis `extensions: None` (`:116`); `schema.rs:92,95` menyediakan field `physics`/`physics_bake` | `engine.physics_rapier` ada di `selected_engines` dan `extensions.physics` terisi, tetapi renderer menerima `physics=None`, `physics_bake=None` |
| **D5** | Kriteria vision tak terukur bisa lolos | `visual_eval.rs:330–345`: `any_uncertain` hanya memicu `Uncertain` bila `!vision_available`; jika `vision_available=true` → `Pass` | “Pass” bisa berarti “sebagian kriteria tidak dinilai” |
| **D6** | Prop tak dikenal menjadi crate identik | `stage.rs:567–576` `_ =>` membuat box coklat generik | `sofa` dan `roket` bisa identik secara bit; tidak ada warning |
| **D7** | E2E 8 skenario tidak membuktikan integrasi | `unified_motion_orchestration_e2e.rs`: scenario 1 menyimulasikan cloth terpisah (`ClothMeshSpec::default`), scenario 2 memanggil `evaluate_intent_with_shared_cache` langsung, scenario 4 memanggil `analyze_pcm_lipsync` langsung; tidak ada assertion `rig_spec.physics_bake.is_some()` | Test lulus meski sambungan orkestrator→renderer bolong |
| **D8** | `T014 = DONE` meski gate gagal | `AUTONOMOUS-BACKLOG.md:26` mencantumkan sendiri `test:parity` 45/58, `test:harness`, `skills:test`, visual regression intermiten | “DONE” bertentangan dengan `DEFINITION-OF-DONE.md` |
| **D9** | Dokumen saling bertentangan | `UNIFIED-MOTION-ORCHESTRATION.md:5` “belum diimplementasikan” vs `unified-motion/README.md:35–41` “Selesai” vs `AUTONOMOUS-BACKLOG.md:20–23` “DONE” | Pembaca tidak tahu status sebenarnya |
| **D10** | Tautan internal rusak (10 tautan) | `ADR-UPSTREAM-PARITY.md` → `raster-360/README.md` (tidak ada); `UNIFIED-MOTION-ORCHESTRATION-AUDIT.md:32` → `.../studio/panels/RigStudioPanel.tsx` (aktual `.../studio/RigStudioPanel.tsx`); `REFERENCE-TO-GAME-KLAD-ANYMOVE-AUDIT.md` → `../../core/...` (kedalaman salah) | Navigasi audit gagal |

Catatan: **D1–D6 adalah perilaku pada `ff3a0fa`.** Working tree saat ini tampak sedang memperbaiki D1/D2 (alias JSON + selector baru). Perbaikan itu belum di-commit, sehingga belum menjadi status repo.

---

## 5. Kredibilitas Bukti Uji

### 5.1 Yang benar-benar diamati pada sesi audit ini (commit `1828cae`/`ff3a0fa`)

| Perintah | Hasil |
|---|---|
| `cargo test -p aetheria-engine --lib motion_registry` | **3 passed; 0 failed** |
| `cargo test -p aetheria-engine --lib feature_selector` | **4 passed; 0 failed** |
| `cargo test -p aetheria-engine --lib motion_orchestrator` | **1 passed; 0 failed** |
| `cargo test -p aetheria-engine --lib visual_eval` | **4 passed; 0 failed** |
| `cargo test -p aetheria-engine --test unified_motion_orchestration_e2e` | **8 passed; 0 failed** |
| `cargo test -p aetheria-rig --lib motion_adapter` | **2 passed; 0 failed** |

### 5.2 Yang dikutip dokumen dan tidak dijalankan ulang di audit ini

| Perintah | Klaim dokumen | Catatan |
|---|---|---|
| `cargo test -p aetheria-engine --test final_project_e2e` | 2 passed | Test nyata ada; tidak dijalankan ulang karena tree bergerak |
| `cargo test -p aetheria-engine --test chickxel_pilar9_16_integration` | 1 passed | Sama |
| `cargo test -p aetheria-motion` | 15+2 passed | Sama |
| `aetheria-rig --features spine-importer` | 28 passed | Sama |
| `npm run test:fast` | “GATE LULUS” di `3278461` | Historis; HEAD tidak hijau |
| `test:parity` | 45/58 | **Gagal** dan diakui di T014 |
| `skills:test` | 0 `mg-*` | **Gagal** |

### 5.3 Kenapa “8 skenario lulus” tidak sama dengan “pipeline terpadu lulus”

Contoh konkret pada `unified_motion_orchestration_e2e.rs`:

- **Scenario 1** memanggil `orchestrate_motion`, lalu membuat `ClothMeshSpec::default()` sendiri dan `simulate_cloth_mesh` sendiri. Ia tidak memeriksa bahwa dokumen hasil orkestrasi membawa cloth yang sama.
- **Scenario 2** memanggil `evaluate_intent_with_shared_cache` (Rapier) secara terpisah. Ia tidak memeriksa `out.doc.extensions.physics` → `RigFilmSpec.physics_bake`.
- **Scenario 4** memanggil `analyze_pcm_lipsync` terpisah. Ia tidak memeriksa track wajah di `out.doc`.
- **Tidak ada** assertion `universal_motion_to_rig_film(&out.doc, ...)?.physics_bake.is_some()`.

Ini menjelaskan kenapa D4 bisa lolos dari suite: test menguji “komponennya bisa dipanggil”, bukan “orkestrator menyambungkannya”.

---

## 6. Perbandingan dengan Referensi Upstream (GitHub)

### 6.1 Motion2MixamoRig — **LULUS TERBATAS** (label dokumen sudah benar)

| Aspek | Upstream (`1000Pro-1997/Motion2MixamoRig`) | Lokal (`core/aetheria-rig/src/bvh_retarget.rs`) | Penilaian |
|---|---|---|---|
| Deteksi kontak | Confidence tumit/bola, `ENTER_CONF=0.8`, `EXIT_CONF=0.5`, `MIN_CONTACT_S=0.1`, `BLEND_S=0.15` | Hysteresis tinggi/kecepatan, `min run 0.08s`, `blend 0.14s`, `clean_stance_mask` | Konsep selaras, **parameter & modalitas berbeda** |
| Dua bola kaki | Ya, tumit + bola | Ya, `ToeL`/`ToeR` + `contact_blend_weights` | Setara konsep |
| Hip reach | Dykstra + closed-form | `hip_reach_delta_two_balls`, 24 iterasi | Setara konsep, **tanpa fixture paritas** |
| Kiralitas/anatomi | Skor chest + toe, `B_rig @ B_skel.T` | `det < 0`, forward dari toe; tanpa skor chest | **Gap**: skor chest tidak ada |
| Stabilisasi L/R 2D | `MIN_TURN_FRAMES=10`, clamp 40–80 px | `min_turn_frames=4`, clamp `0.03w..0.14w` | Konstanta & cakupan beda |

Tidak ada klaim 100% sama. Yang terbukti: modul retarget lokal teruji, bukan paritas lintas-bahasa.

### 6.2 Chickxel — **Limited (core parity, bukan 1:1)**

Sumber diperiksa pada `7e6afe5b449876223a17902c55ec4ea047604cc5`:

| Upstream | Perilaku upstream | Lokal | Penilaian |
|---|---|---|---|
| `src/Chickxel.Core/AiDraw/AiDrawPlan.cs` | Aksi `idle/walk/run/attack/jump/hurt/death/custom`, frame default, key pose, loop vs one-shot | Pipeline gerak/planner lokal + `aetheria-motion.js`; tidak ada pemetaan aksi 1:1 dengan frame default yang sama | **Tidak ada uji paritas 1:1** |
| `src/Chickxel.Core/Edit/UndoStack.cs` | `IUndoCommand`, group undo, capacity, redo, patch | `TurnTxGuard` + `checkpoint` + `record_operation` (Rust) dan undo store frontend | Konsep transaksi ada; model undo berbeda |
| `src/Chickxel.App/Ai/PixelTools.cs` | Tool pixel/reference berbasis C#/Skia | `AM.pixelateCanvas`, `AM.extractSubjectMatte`, `AM.drawWindPuppet` (JS Canvas/WebGL2) | Fungsional, algoritma & bahasa beda |
| `src/Chickxel.App/Ai/AiCli.cs` | System prompt, aturan izin, loop visual review | `runner.rs`, `plan_executor.rs`, `visual_eval.rs` | Konsep ada; perilaku tidak identik |

Kesimpulan: klaim “parity core verified” masuk akal untuk **konsep dan fungsi**, tetapi tidak untuk **paritas perilaku 1:1**. Label yang lebih tepat: **Implemented + parity core spot-checked**, bukan “Selesai penuh”.

### 6.3 Modly — **Subset by Design**

Upstream memiliki registry `mesh_ops` generik. Lokal `mesh_process.rs` hanya allowlist `subsurf/solidify/cloth_folds/shrinkwrap/curve_ribbon` + `PlanExecutor`. ADR sudah menyebut ini *Subset by Design (Implemented)* dan Fase 6 (external adapter/registry dinamis) ditunda. **Tidak ada gap tersembunyi** selama tidak diklaim paritas penuh.

### 6.4 Spine Runtimes — **Clean-room subset**

Lokal `AnimationState` mendukung multi-track, crossfade, queue, hold, additive, event. Yang tidak ada: paritas penuh `mixingFrom` multi-level, listener C#/TS lengkap, parser `.skel` proprietary. 28 test yang diklaim lulus mendukung subset, bukan paritas penuh. **Limited.**

### 6.5 Raster-360 / Character Sheet / Agent Asset — **Implemented dengan batas sintetis**

Test yang ada membuktikan fungsi deterministik (OKLab, turnaround, visual hull, sheet split, manifest, job ledger) pada fixture sintetis. Tidak ada bukti karakter nyata multi-view → rig → film 360° yang dijalankan pada audit ini. **Limited (synthetic).**

---

## 7. Kontradiksi & Dokumen Basi (ringkas)

1. **Unified Motion:** “belum diimplementasikan” (spesifikasi) vs “Selesai 1–6” (index) vs “DONE” (backlog) → tiga status untuk objek yang sama.
2. **T014:** “DONE” vs daftar gate gagal di baris yang sama.
3. **Backlog:** baseline `1682bb8`, status “all actionable closed”, padahal HEAD `ff3a0fa` dan tree kotor.
4. **Final Project:** “seluruh fase telah diimplementasikan” vs Workstream B frontend `[ ]`.
5. **Chickxel:** “Selesai & teruji” vs `visual_eval` yang bisa `Pass` tanpa semua kriteria terukur.
6. **Link:** 10 tautan internal rusak (lihat D10).
7. **`raster-360/README.md`** dirujuk oleh ADR tetapi tidak ada; folder hanya berisi laporan/QA.

---

## 8. Apa yang Sudah Benar-Benar Selesai (agar penilaian seimbang)

Hal-hal berikut bukan sekadar dokumen; kode dan test-nya ada dan lulus pada sesi ini atau dilaporkan dengan bukti kuat:

- Registry motion 12 engine + resolusi DAG + penolakan `[PERIKSA]` untuk unavailable (`motion_registry` 3/3).
- Feature selector 4-status dan fallback `Unavailable` (4/4) — meski algoritma token masih cacat (D1/D2).
- Orkestrator + HTTP/tool adapter + coordinator 8 tahap (test unit lulus).
- XPBD/cloth refinement + skin backstop tether (`cloth_sim`/`skin25d` 7/7 dilaporkan).
- Raster vectorize OKLab, turnaround bake, visual hull, sheet split, auto-rig hull, cutout rig (test sintetis lulus).
- Asset manifest `aetheria.assets.v1`, review contract, `STALE_SOURCE_HASH`, job ledger idempoten.
- Film project backend: schema, continuity, 4-bus audio config, timeline ops, render cache, QC 4-level, HTTP roundtrip (`final_project_e2e` 2 test).
- Transaksi agent: `TurnTxGuard`, checkpoint, `record_operation`, rollback.
- Spine subset: `AnimationState`, constraints, skin25d.
- Prompt 23/24 **infrastruktur** (M0–M3) dan test sintetis.

---

## 9. Prioritas Penutupan (agar bisa naik dari “Selesai sebagian”)

1. **Sambungkan extension ke konsumen renderer.** `universal_motion_to_rig_film` harus memetakan `doc.extensions.physics`/`mocap`/`secondary` ke `RigFilmSpec.physics`/`physics_bake` (atau membakar lewat `bake`), lalu tambah assertion E2E yang memeriksa field itu.
2. **Perbaiki pemilihan fitur** dengan tokenisasi/alias eksak (bukan substring), dan selalu hasilkan sinyal `unsupported` saat tidak ada capability yang cocok. Kerjakan sampai test kontra-contoh (`island`, `panik`, `panci`, `jalan raya`, `waterfall`, `naga terbang`, `menari`, `berenang`) lulus.
3. **Perketat `visual_eval`:** `passed=None` pada kriteria vision wajib menghasilkan `Uncertain`/`Fail`, bukan `Pass`.
4. **Hentikan fabrikasi adegan:** ambil posisi aktor, kamera, dan timing dari intent/shot; jangan hardcode `aria`, `[0,1.45,3.6]`, dan satu window.
5. **Jalankan Workstream B** (typecheck/build/vitest/Playwright/audio 4-bus/render mode/QC target) di tree beku, lalu perbarui T014 dengan status faktual.
6. **Rekonsiliasi status dokumen** (satu tabel status tunggal) dan perbaiki 10 tautan rusak.
7. **Tutup item owner** (Prompt 23 M4, Prompt 24 aset nyata) atau tandai `Deferred` dengan persetujuan tertulis.

---

## 10. Batasan Audit Ini

- Tidak menjalankan `cargo test --workspace`, `npm run test:fast`, Playwright, atau live LLM; tree sedang diedit proses lain dan gate penuh sudah didokumentasikan gagal di T014.
- Perbandingan upstream bersifat **spot-check** pada file/komit yang dipin dokumen, bukan diff baris-per-baris seluruh repo upstream.
- Penilaian artistik/visual tidak dilakukan; hanya struktur, fungsi, dan bukti test.
- Working tree saat ini mungkin sudah memperbaiki D1/D2; laporan ini sengaja menilai commit `ff3a0fa` agar dapat direproduksi.

---

## 11. Putusan Akhir

| Pertanyaan | Jawaban |
|---|---|
| Apakah semua yang didokumentasikan sudah diimplementasikan? | **Tidak.** Backend besar sudah ada; frontend/E2E, paritas upstream, dan beberapa sambungan pipeline belum. |
| Apakah “kriteria lulus” benar-benar terpenuhi? | **Sebagian.** Unit/integration test banyak yang lulus, tetapi kriteria 100% (`COMPLETION-PLAN-100.md` §0) dan gate penuh tidak. |
| Apakah fungsi yang diklaim benar-benar bekerja sesuai referensi? | **Untuk subset clean-room: ya, secara fungsional.** Untuk paritas 1:1: **tidak terbukti**; Motion2MixamoRig bahkan sudah jujur berlabel `LULUS TERBATAS`. |
| Status maksimum yang jujur | **Selesai sebagian** |
