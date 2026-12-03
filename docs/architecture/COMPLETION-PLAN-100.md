# Rencana Menuju 100% Selesai (Docs vs Implementasi)

- **Tanggal:** 2026-12-03
- **Dasar:** [`AUDIT-DOCS-CODE-REFERENCE-2026-12-03.md`](AUDIT-DOCS-CODE-REFERENCE-2026-12-03.md)
- **Tujuan:** setiap butir di `docs/` punya status final yang jujur: **selesai + bukti**, **non-goal disetujui owner**, atau **terblokir dengan aksi owner**. Tidak ada klaim "belum" yang basi dan tidak ada klaim "selesai" tanpa test.

---

## 0. Definisi 100%

"100% selesai" **bukan** berarti semua proposal riset wajib dikoding. Artinya:

1. Setiap dokumen fase/roadmap sudah diklasifikasikan: **Implemented**, **Deferred (approved)**, atau **Blocked (owner)**.
2. Setiap item **Implemented** punya test nyata yang lulus di `HEAD`.
3. Setiap item **Deferred** punya alasan tertulis + persetujuan owner (ADR/catatan).
4. Setiap item **Blocked** punya daftar input owner yang spesifik.
5. Semua dokumen tidak lagi memuat klaim bertentangan dengan kode.
6. Gate penuh `DEFINITION-OF-DONE.md` lulus pada tree beku.

Tanpa enam poin ini, status maksimum adalah **Selesai sebagian**.

### Yang dihitung sebagai bukti 100% vs tidak

**Dihitung (test nyata sudah dijalankan pada audit ini):**
- `cargo test -p aetheria-rig --lib` -> 167 passed.
- `cargo test -p aetheria-rig --test p24_character_pipeline` -> 3 passed.
- `cargo test -p aetheria-engine --lib ...sheet_ingest...` -> 1 passed.
- `cargo test -p aetheria-engine --lib ...mesh_process...` -> 1 passed.
- Test Final Project backend: `film_project` 3, `film_continuity` 1, `cloud_manager` 4, `film_timeline_ops` 1, `render_cache` 2, `film_qc` 1, `final_project_e2e` 1.

**Tidak dihitung (masih `LULUS TERBATAS` / belum 100%):**
- Klaim historis Chickxel Fase 0–8 (`3278461`) tanpa audit ulang di `HEAD`.
- Final Project frontend: `vitest`, `typecheck`, `build`, Playwright/FFmpeg belum dijalankan.
- Raster-360 P0–P3: hanya klaim implementation report.
- Spine P0–P3: subset, bukan paritas penuh.
- Motion2MixamoRig: konsep mirip, parameter berbeda, tanpa test paritas.
- Prompt 23: M0–M3 diklaim selesai, tetapi held-out/M4/lembar buta belum.
- Prompt 24: T1–T5/T7–T10 hanya sintetis; T6/T8 nyata belum.
- Semua item yang hanya punya "implementation report" tanpa test yang saya jalankan.

**Tidak dihitung sama sekali:** klaim dokumen, nama fungsi, atau file yang ada tanpa test/call-site.

---

## 1. Kondisi awal yang harus dibereskan dulu (urutan wajib)

> **Peringatan multi-agent:** working tree saat ini berisi perubahan besar dari pekerjaan Final Project (20 modified + 13 untracked). Jangan menjalankan dua build/agent pada tree yang sama. Gunakan `git worktree` terpisah atau tunggu sampai satu pekerjaan di-commit.

- [ ] **F1. Bekukan pekerjaan Final Project.** Satu owner menyelesaikan, menguji, lalu commit semua file Final Project (`core/aetheria-engine/src/studio/film_*`, `render_cache.rs`, `apps/src/...`, `core/aetheria-engine/tests/final_project_e2e.rs`, dua dokumen `FINAL-PROJECT-*.md`).
- [ ] **F2. Commit perbaikan Prompt 24.** `sculpt25d.rs`, `character_blueprint.rs`, `PROMPT-23-24-REMAINING.md` (test regresi sudah lulus).
- [ ] **F3. Commit laporan audit + rencana ini.**
- [ ] **F4. Pastikan tree bersih** sebelum gate penuh: `git status --short` kosong.

---

## 2. Workstream A — Perbaiki dokumen basi (tanpa owner)

Effort: **S**. Tidak menyentuh runtime.

- [ ] `docs/architecture/karakter/TEMPLATE-GERBANG.md:24-26`: hapus klaim `COMPILE_ERR` dan "offset diabaikan"; sesuaikan checklist `STOP-0` poin 6.
- [ ] `docs/architecture/modly-adaptation/README.md:48`: hapus klaim test gagal; catat hasil aktual.
- [ ] `docs/references/spine-runtimes/SPINE-RUNTIMES-MOTION-ADOPTION.md:422`: ubah gap P0 menjadi "subset implemented".
- [ ] `docs/architecture/final-project/README.md`: tandai `FINAL-PROJECT-AUDIT-GAP.md` sudah ada dan Fase 1–7 punya implementation report.
- [ ] `docs/architecture/chickxel-extension/CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`: tambahkan banner bahwa implementation report `3278461` supersedes snapshot.
- [ ] `docs/README.md`: tambahkan link audit + rencana ini.

**Gate A:** `git grep -n "Belum dibuat\|COMPILE_ERR\|tidak ditemukan di customChains" docs` tidak memuat klaim yang bertentangan dengan kode.

---

## 3. Workstream B — Verifikasi Final Project sampai frontend

Effort: **M**. Backend sudah lulus test terarah; frontend belum.

- [ ] Jalankan `npm run typecheck`.
- [ ] Jalankan `npm run build`.
- [ ] Jalankan `cd apps; npx vitest run` (termasuk `sceneAudioUtils.test.ts`, `filmTimelineOps.test.ts`, `motionCurveMath.test.ts`).
- [ ] Jalankan E2E film nyata: `npx playwright test e2e/<spec-final-project>.spec.ts`.
- [ ] Uji audio 4-bus end-to-end: `Dialogue`, `Music`, `Ambient`, `Sfx` + ducking + batas `-1.0 dBTP`.
- [ ] Uji `RenderMode` `Preview/Shot/Scene/FullFilm` + cache invalidasi per shot.
- [ ] Uji QC 4-level (`Animation`, `Visual`, `Audio`, `FilmCoherence`) menghasilkan target `sceneId/shotId/audioClipId`.

**Gate B:** semua perintah di atas lulus 2× berturut-turut dari keadaan bersih. Jika gagal, perbaiki kode, bukan menurunkan test.

---

## 4. Workstream C — Audit ulang Chickxel di HEAD

Effort: **M**. Laporan historis tidak cukup.

- [ ] Untuk Pilar 9–16, cocokkan kode di `HEAD` dengan acceptance criteria tiap fase `FASE-*.md`.
- [ ] Jalankan `cargo test -p aetheria-engine --test chickxel_pilar9_16_integration`.
- [ ] Jalankan benchmark 12 skenario: `cargo test -p aetheria-engine --lib ai_benchmark`.
- [ ] Perbarui `CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md` dengan commit `HEAD` saat verifikasi.
- [ ] Ubah `CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md` menjadi arsip historis atau hapus klaim aktif.

**Gate C:** laporan menyebut commit, perintah, dan hasil aktual; tidak ada pilar parsial yang diklaim selesai.

---

## 5. Workstream D — Prompt 23 (`MAKSUD`)

Effort: **S** engineering + **owner**.

Engineering sudah selesai (M0–M3). Sisa butuh owner:

- [ ] Owner menyetujui/menyunting 20 brief `dev` + ambang `(*)`.
- [ ] Owner menulis **≥10 brief held-out** dengan kalimat sendiri (`held-001..010`).
- [ ] Bekukan SHA-256 held-out dan catat di `MAKSUD-SUITE.md`.
- [ ] Bangkitkan lembar buta ≥20 sampel + berkas kunci terpisah.
- [ ] Owner menilai lembar buta ("sesuai maksud? ya/tidak").
- [ ] Owner memberi izin tertulis `GO M4 <anggaran maks token>`.
- [ ] Jalankan M4 `pass@2` + interval Wilson 95%, catat token dan error tanpa saran.
- [ ] Opsional: lengkapi `dev-*.handwritten.json` sampai 20/20; jika tidak, tandai **Deferred**.

**Gate D:** `MAKSUD-GERBANG` H3 dan H11 punya hasil aktual atau status **Deferred** yang disetujui owner.

---

## 6. Workstream E — Prompt 24 karakter nyata

Effort: **M** engineering + **owner asset**.

- [ ] Owner meletakkan `scratch/refs/<id>-sheet.png` (gitignored).
- [ ] Owner konfirmasi 6 poin `STOP-0`:
  1. target stilisasi mirip, bukan replika piksel;
  2. tampak otoritatif + arah hadap samping;
  3. peta 8 ekspresi ke 39 preset `face_atlas`;
  4. ambang akhir T6;
  5. lisensi/izin lembar;
  6. kebijakan primitif baru (sudah ada `offset`/`rotDeg`).
- [ ] Ukur tinggi 5 tampak, garis tanah, palet OKLab, plafon `IoU(depan, cermin(belakang))`, baseline 5 yaw.
- [ ] Tulis `docs/architecture/karakter/<id>-GERBANG.md`.
- [ ] Susun `characters/<id>/blueprint.json`; loop build → render 5 yaw → `compare_silhouette` maksimal 12 iterasi.
- [ ] Terapkan 8 ekspresi + prop keranjang+gandum + 5 pose aksi lewat `mesh_deform_qa`.
- [ ] Render film 360° + 2 pose `2×` deterministik + lembar buta + daftar celah jujur.
- [ ] Jika owner mengizinkan: `GO M4` untuk uji LLM menulis blueprint.

**Gate E:** T1–T11 punya hasil nyata. T6/T8 tidak boleh "lulus" hanya dari fixture sintetis.

---

## 7. Workstream F — Keputusan paritas upstream

Effort: **M/L** tergantung keputusan owner. Ini yang mencegah "selamanya belum 100%".

Buat satu ADR: `docs/architecture/ADR-UPSTREAM-PARITY.md`.

- [ ] Tentukan target per upstream:
  - **Modly**: registry generik wajib, atau `mesh_process` MVP dianggap cukup?
  - **Spine**: paritas `AnimationState` penuh wajib, atau subset P0/P1 dianggap cukup?
  - **Motion2MixamoRig**: foot-lock berbasis confidence & skor chest+toe wajib, atau hysteresis tinggi/kecepatan diterima?
  - **Raster-360**: auto-skeleton penuh wajib, atau auto-rig 19-bone diterima?
  - **Agent Asset**: P0–P2 cukup, atau P3 reskin wajib?
- [ ] Untuk setiap item "wajib": buat test paritas/fixture.
- [ ] Untuk setiap item "tidak wajib": tandai **Deferred** + alasan + pemilik keputusan.
- [ ] Hapus klaim "100% sama" dari dokumen mana pun yang tidak punya test paritas.

**Gate F:** semua gap upstream punya status final; tidak ada lagi "Belum" tanpa pemilik.

---

## 8. Workstream G — Gate penuh dan penutupan

Effort: **S** (setelah F selesai). Jalankan pada tree beku, sekali.

```powershell
# Statis + frontend
npm run typecheck
npm run build
cd apps; npx vitest run; cd ..

# Rust
cargo check --workspace --tests
cargo test --workspace

# Gate repo (1x di akhir)
npm run test:fast

# E2E sesuai area yang berubah
npm run test:e2e
npm run test:mesh-process
npm run test:parity
npm run test:engine
```

- [ ] Semua perintah lulus; simpan log.
- [ ] Setiap item **Implemented** punya test nyata (unit/integration/E2E tanpa mock pada lapisan yang diubah). Klaim dokumen, nama fungsi, atau file yang ada tidak dihitung.
- [ ] Tidak ada test di-skip/dilonggarkan.
- [ ] `git status --short` bersih.
- [ ] Perbarui tabel status di semua dokumen fase menjadi **Implemented / Deferred / Blocked**.
- [ ] Baru setelah itu boleh menulis "Selesai" di laporan penutup.

---

## 9. Urutan eksekusi yang disarankan

```text
F1–F4  (bekukan + commit)
  -> A (perbaiki dokumen basi)
  -> B (verifikasi Final Project frontend)
  -> C (audit Chickxel HEAD)
  -> D (owner Prompt 23)
  -> E (owner Prompt 24)
  -> F (ADR paritas upstream)
  -> G (gate penuh + penutupan)
```

B dan C bisa paralel jika memakai worktree terpisah dan file ownership disjoint. D dan E menunggu owner, bukan menunggu kode.

---

## 10. Tabel status dokumen yang harus diisi

Isi tabel ini di akhir; jangan mengandalkan narasi.

| Dokumen | Status final | Bukti (commit + perintah) | Owner |
|---|---|---|---|
| `chickxel-extension/README.md` + fase | Implemented / Deferred / Blocked | `cargo test -p aetheria-engine --test chickxel_pilar9_16_integration` | |
| `final-project/README.md` + fase | Implemented / Deferred / Blocked | `npm run test:e2e`, `cargo test -p aetheria-engine --test final_project_e2e` | |
| `gerak/README.md` + fase + QA | Implemented / Deferred / Blocked | `MAKSUD-GERBANG` H1–H12 | |
| `karakter/TEMPLATE-GERBANG.md` | Implemented / Deferred / Blocked | `<id>-GERBANG.md`, T1–T11 | |
| `raster-360/*-IMPLEMENTATION-REPORT.md` | Implemented / Deferred / Blocked | test modul terkait | |
| `modly-adaptation/README.md` | Implemented (F0–5,7) / Deferred (F6) | `cargo test -p aetheria-engine --lib mesh_process` | |
| `spine-runtimes/*` | Implemented / Deferred | `cargo test -p aetheria-rig --lib animation_state` | |
| `agent-asset-pipelines/*` | Implemented / Deferred | test `asset_manifest`, `job_ledger`, `cutout_assist`, `motion_qa` | |
| `motion2mixamorig/*` | Implemented / Deferred | test retarget + fixture paritas | |

---

## 11. Risiko yang harus dijaga

1. **Dua agent menulis file sama** -> gunakan worktree + branch terpisah; `Cargo.toml` dibekukan.
2. **M4 berbayar** -> jangan jalankan tanpa izin tertulis dan anggaran maksimum.
3. **Aset karakter tidak berlisensi** -> minta konfirmasi owner sebelum masuk workspace aset.
4. **Menurunkan test agar lulus** -> dilarang; perbaiki kode atau tandai **Deferred** dengan persetujuan.
5. **Mengklaim paritas dari nama fungsi** -> wajib fixture/test perilaku, bukan sekadar mirip nama.
6. **Dokumen baru untracked tertinggal** -> commit atau hapus; jangan biarkan status `??` menyamarkan pekerjaan.
