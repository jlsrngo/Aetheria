# Ekstensi Chickxel — Dokumen Implementasi per Fase

**Status:** rencana implementasi, bukan laporan kondisi terkini. Untuk status terbukti,
baca [Gap Analysis](CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md) dan cocokkan baseline commit
dengan `main` sebelum memakai temuannya.

Folder ini memecah **Pilar 9–16** dari
[`docs/architecture/chickxel-extension/AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md)
menjadi dokumen kerja per fase yang bisa dieksekusi agen implementasi tanpa membuka
seluruh blueprint setiap kali.

Dokumen ini **bukan pengganti blueprint**. Blueprint tetap menjadi sumber persyaratan;
dokumen fase menjelaskan *cara* memenuhinya di arsitektur Aetheria saat ini, dengan
contoh kode yang diambil langsung dari repositori Chickxel.

---

## 1. Cara memakai dokumen ini

1. Baca fase secara berurutan. Fase 1–7 bergantung pada Fase 0; Fase 8 terakhir.
2. Sebelum menulis kode, baca **§3 Peta file Aetheria** dan **§4 Referensi Chickxel**.
3. Contoh C# dari Chickxel adalah **referensi perilaku**, bukan kode drop-in.
   Terjemahkan ke Rust/TypeScript sesuai pola repo (lihat §5 setiap fase).
4. Selesaikan **§11 Checklist eksekusi** dan buktikan **§8 Acceptance criteria**
   dengan test nyata sebelum menandai fase selesai.
5. Jangan mengubah lisensi. Proyek tetap **GPL-3.0-or-later**.

---

## 2. Urutan dan ketergantungan fase

```text
FASE 0  Audit & gap analysis
   │
   ├── FASE 1  Project Context Engine          (Pilar 9)
   ├── FASE 2  Instruksi & Kapabilitas         (Pilar 10 + 12)
   │      │
   │      └── FASE 3  Perencanaan & Orkestrasi (Pilar 11)
   │
   ├── FASE 4  Evaluasi Visual                 (Pilar 13)
   ├── FASE 5  Transaksi & Riwayat             (Pilar 14)
   ├── FASE 6  Pengetahuan Visual              (Pilar 15)
   └── FASE 7  Benchmark & Regresi             (Pilar 16)
              │
              └── FASE 8  Integrasi & Dokumentasi
```

Aturan praktis:

- **Fase 1 + 2** boleh berjalan paralel setelah Fase 0.
- **Fase 3** membutuhkan kontrak konteks (Fase 1) dan katalog tool/skill (Fase 2).
- **Fase 4 + 5** membutuhkan tool eksekusi/render yang sudah stabil.
- **Fase 6** membutuhkan kontrak metadata referensi; boleh paralel dengan Fase 4.
- **Fase 7** mengukur semua fase; mulai setelah minimal Fase 1–5 punya jalur end-to-end.
- **Fase 8** tidak boleh menambah fitur baru; hanya integrasi, pembersihan, dan gate.

---

## 3. Status awal yang harus diverifikasi ulang

Angka di bawah berasal dari audit sumber, bukan klaim final. Fase 0 wajib
memverifikasi ulang sebelum implementasi dimulai.

| Pilar | Nama | Perkiraan status awal | Bukti utama yang sudah ada |
|---|---|---:|---|
| 9 | Project Context Engine | ~25% | `tool/catalog.rs`, `tool/snapshot.rs`, `studio/film_state.rs` |
| 10 | AI Instruction & Skill System | ~30% | `tool/skill_*`, `session/agent_turn/context.rs` |
| 11 | Agent Planner & Orchestrator | ~15% | `session/agent_turn/runner.rs`, `tool/tasks.rs` |
| 12 | Dynamic Tool Capability System | ~35% | `tool/catalog.rs`, `tool/profiles.rs`, `tool/tool_input_repair.rs` |
| 13 | Evaluasi Visual & Koreksi | ~30% | `studio/preview_capture.rs`, `studio/reference_compare.rs`, `tool/preview_film.rs` |
| 14 | Transaksi AI & Riwayat | ~35% | `tool/snapshot.rs`, `session/agent_turn/turn_finalize.rs` |
| 15 | Pengetahuan Visual & Referensi | ~55% | `tool/visual_search.rs`, `tool/reference_management.rs`, `studio/visual_hash.rs` |
| 16 | Benchmark AI End-to-End | ~20% | `benchmarks/`, test Rust/Playwright yang ada |

Status ini **tidak boleh** dipakai sebagai dasar "sudah selesai". Setiap fase harus
menghasilkan bukti baru (test, artefak, atau laporan terukur).

---

## 4. Konvensi dokumen fase

Setiap file fase memakai struktur yang sama:

1. Tujuan dan definisi selesai.
2. Ruang lingkup (in/out of scope).
3. Peta file Aetheria yang disentuh.
4. Referensi Chickxel (path + permalink commit).
5. Pola implementasi Chickxel (kutipan kode asli).
6. Desain Aetheria yang diusulkan (Rust/TS, kontrak data).
7. Deliverable.
8. Acceptance criteria.
9. Failure cases.
10. Rencana pengujian.
11. Checklist eksekusi.
12. Risiko dan catatan integrasi.

---

## 5. Referensi Chickxel

Semua kutipan C# di dokumen fase diambil dari:

- Repositori: <https://github.com/1000Pro-1997/Chickxel>
- Commit baseline: `7e6afe5b449876223a17902c55ec4ea047604cc5`
  (`feat(animation): preview dragged files on the stage and drop them there`)

Permalink memakai bentuk:

```text
https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/<path>#L<start>-L<end>
```

### Peta konsep C# → Aetheria

| Chickxel (C#) | Peran | Padanan Aetheria |
|---|---|---|
| `PixelTools.GetDocument` | snapshot dokumen untuk AI | `tool/snapshot.rs`, modul konteks baru di `session/agent_turn/` |
| `PixelTools.ListTools` + `McpServer` | katalog & dispatch tool | `tool/catalog.rs`, `tool/mod.rs`, `tool/profiles.rs` |
| `AiToolGroups` / `AiGuides` | skill & grup tool yang bisa dimatikan | `tool/skill_registry.rs`, `tool/skill_manager.rs`, `session/agent_turn/context.rs` |
| `AiDrawPlanner` | dekomposisi aksi → pose/frame | `tool/universal_motion_tool.rs`, `tool/storyboard_planner.rs` |
| `AiCli.VisualReviewPrompt` | loop render → lihat → nilai → koreksi | `studio/reference_compare.rs`, `tool/preview_film.rs`, `studio/fidelity_guard.rs` |
| `UndoStack` / `SpriteProject.History` | transaksi & undo | `tool/snapshot.rs`, checkpoint di `session/agent_turn/turn_finalize.rs` |
| `ReferenceItem` / `ReferenceSearch` / `ReferenceAnalysis` | metadata + retrieval referensi | `tool/reference_management.rs`, `tool/visual_search.rs`, `studio/visual_hash.rs` |
| `AiDrawTests` / `ReferenceLibraryTests` / `UndoHistoryTests` | test perilaku | test Rust/Playwright + benchmark baru |

---

## 6. Aturan kerja yang tidak boleh dilanggar

- **Dokumen saja pada batch ini.** Jangan mengimplementasikan pilar di batch pembuatan
  dokumen; implementasi dikerjakan agen berikutnya per fase.
- **Jangan menyentuh 7 file rig yang sudah kotor** di worktree `E:\JS\Aetheria`:
  `gbuffer_pass.rs`, `renderer.rs`, `scene.rs`, `sdf_extrude.rs`,
  `shaders/gbuffer_outline.wgsl`, `shaders/toon_gbuffer.wgsl`, `stage.rs`.
- **Jangan commit file rig tersebut.** Stage hanya file dokumentasi/fase yang relevan.
- **Jangan mengubah lisensi.** Tetap GPL-3.0-or-later.
- **Jangan menduplikasi runtime.** Dokumen fase harus memakai modul yang sudah ada
  (`visual_hash`, `reference_compare`, `preview_capture`, `fidelity_guard`,
  `snapshot`, `tool/profiles`) sebelum membuat modul baru.
- **Jangan mengklaim skor visual tanpa melihat render.** Semua evaluasi visual harus
  punya artefak (PNG/frame/video) dan kriteria yang bisa ditelusuri.

---

## 7. Definisi selesai tingkat fase

Sebuah fase baru boleh ditandai selesai jika:

1. Semua deliverable ada di path yang disepakati.
2. Acceptance criteria diuji, bukan hanya diklaim.
3. Jalur gagal (failure path) punya test atau bukti reproduksi.
4. Tidak ada regresi pada gate yang sudah ada (`cargo check --workspace --tests`,
   test crate terkait, dan spec Playwright yang relevan).
5. Laporan fase memuat:
   - commit hash,
   - perintah verifikasi + hasil,
   - artefak (path PNG/JSON/log),
   - hal yang belum diverifikasi dan alasannya.

---

## 8. Indeks fase

| Fase | Dokumen | Pilar | Deliverable utama |
|---|---|---|---|
| 0 | [FASE-0-AUDIT-GAP-ANALYSIS.md](FASE-0-AUDIT-GAP-ANALYSIS.md) | audit | [`CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`](CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md) (historical snapshot; refresh before using as current status) |
| 1 | [FASE-1-PROJECT-CONTEXT.md](FASE-1-PROJECT-CONTEXT.md) | 9 | kontrak context snapshot + retrieval + freshness |
| 2 | [FASE-2-INSTRUKSI-KAPABILITAS.md](FASE-2-INSTRUKSI-KAPABILITAS.md) | 10, 12 | skill registry, instruksi domain, katalog & validasi tool |
| 3 | [FASE-3-PERENCANAAN-ORKESTRASI.md](FASE-3-PERENCANAAN-ORKESTRASI.md) | 11 | intent, task plan, dependency graph, state machine |
| 4 | [FASE-4-EVALUASI-VISUAL.md](FASE-4-EVALUASI-VISUAL.md) | 13 | capture → evaluate → correct loop |
| 5 | [FASE-5-TRANSAKSI-RIWAYAT.md](FASE-5-TRANSAKSI-RIWAYAT.md) | 14 | AI transaction, commit/rollback, undo/redo, concurrency |
| 6 | [FASE-6-PENGETAHUAN-VISUAL.md](FASE-6-PENGETAHUAN-VISUAL.md) | 15 | metadata referensi + retrieval + integrasi planner |
| 7 | [FASE-7-BENCHMARK-REGRESI.md](FASE-7-BENCHMARK-REGRESI.md) | 16 | suite skenario, metrik, regresi reproducible |
| 8 | [FASE-8-INTEGRASI-DOKUMENTASI.md](FASE-8-INTEGRASI-DOKUMENTASI.md) | integrasi | semua pilar tersambung, dokumen usang dibersihkan |
