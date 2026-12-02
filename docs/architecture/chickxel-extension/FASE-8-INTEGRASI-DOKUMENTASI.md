# FASE 8 — Integrasi dan Dokumentasi

> **Pilar:** Integrasi semua Pilar 9–16  
> **Blueprint:** [`§13 Fase 8`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#fase-8--integrasi-dan-dokumentasi) · [`§14 Hasil Akhir yang Diharapkan`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md#14-hasil-akhir-yang-diharapkan)  
> **Referensi Chickxel:** commit `7e6afe5`  
> **Dependensi:** Fase 0–7  
> **Status awal:** belum dimulai; menunggu implementasi fase sebelumnya

## 1. Tujuan

Menyambungkan semua pilar menjadi satu sistem yang koheren, menghapus duplikasi,
memperbarui dokumentasi arsitektur, dan memastikan tidak ada gap kritis sebelum
klaim "selesai".

Definisi selesai: semua Pilar 9–16 terhubung end-to-end, gate utama lulus, dokumen
arsitektur mutakhir, dan laporan implementasi final tersedia.

## 2. Ruang lingkup

### In scope

- Integrasi runtime: context → skill/tool → planner → execution → capture → evaluation → correction → transaction.
- Konsolidasi duplikasi/legacy yang diidentifikasi Fase 0.
- Pembaruan dokumen arsitektur dan AGENTS references.
- Verifikasi gate (cargo/npm/playwright/benchmark subset).
- Laporan implementasi final.

### Out of scope

- Fitur baru di luar Pilar 9–16.
- Refactor besar yang tidak dibutuhkan integrasi.
- Perubahan lisensi.

## 3. Peta file Aetheria

| Area | File kunci | Tugas integrasi |
|---|---|---|
| Prompt & turn | `session/agent_turn/context.rs`, `runner.rs`, `turn_finalize.rs` | pastikan snapshot, skill, plan, eval, tx terhubung |
| Tool runtime | `tool/catalog.rs`, `tool/mod.rs`, `tool/profiles.rs` | satu katalog, validasi, audit, scope konsisten |
| Visual loop | `tool/preview_film.rs`, `studio/preview_capture.rs`, `studio/reference_compare.rs`, `studio/fidelity_guard.rs` | capture/eval/correction memakai artefak nyata |
| Referensi | `tool/reference_management.rs`, `tool/visual_search.rs`, `studio/visual_hash.rs` | retrieval dipakai planner/eval |
| Riwayat | `tool/snapshot.rs`, `transaction` module baru | commit/rollback konsisten |
| Docs | `docs/architecture/*.md`, `AGENTS.md` | perbarui state, hapus klaim usang |
| Benchmark | `benchmarks/ai-e2e/`, `scripts/run-visual-regression.mjs` | gate regresi |

## 4. Referensi Chickxel

Fase 8 tidak menyalin satu fitur Chickxel; ia memakai pola integrasi yang sama:
tool discovery, scope, prompt domain, execution, review, dan riwayat saling
terhubung.

| Pola Chickxel | Sumber | Pelajaran integrasi |
|---|---|---|
| `tools/list` difilter scope, `tools/call` menolak scope | [`McpServer.cs` L606–L671](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/McpServer.cs#L606-L671) | daftar tool dan enforcement harus satu sumber |
| Guide dimatikan jika toolnya mati | [`AiAssist.cs` L259–L281](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiAssist.cs#L259-L281) | skill tidak boleh mengarah ke tool tak tersedia |
| Visual review pakai composite nyata | [`AiCli.cs` L162–L166](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.App/Ai/AiCli.cs#L162-L166) | evaluasi harus terhubung ke capture |
| Satu turn = satu undo step | [`UndoStack.cs` L75–L113](https://github.com/1000Pro-1997/Chickxel/blob/7e6afe5b449876223a17902c55ec4ea047604cc5/src/Chickxel.Core/Edit/UndoStack.cs#L75-L113) | transaksi harus membungkus seluruh turn |

## 5. Desain integrasi

### 5.1 Alur end-to-end kanonik

```text
User prompt
  -> ProjectContextSnapshot (F1)
  -> Skill selection + ToolCatalog (F2)
  -> Intent/TaskPlan/DAG (F3)
  -> Tx begin + checkpoint (F5)
  -> Tool execution / render (F2,F3)
  -> Capture + VisualEvaluation (F4)
  -> Correction loop (F3,F4,F5)
  -> Commit / rollback (F5)
  -> Final report + benchmark artefacts (F7,F8)
```

### 5.2 Kontrak integrasi

Setiap tahap menghasilkan artefak yang bisa diperiksa:

| Tahap | Artefak | Consumer |
|---|---|---|
| Context | `ProjectContextSnapshot` | planner, validator, prompt |
| Capability | selected skills + allowed tools | planner, validator |
| Plan | `TaskPlan` | executor, tasks UI, audit |
| Execution | `ToolResult[]` | tx, evaluator, report |
| Evaluation | `VisualEvaluation` | planner correction, report |
| Transaction | `CommitReport`/`CancelReport` | final answer, history |
| Benchmark | scenario report | regresi/CI |

### 5.3 Konsolidasi duplikasi

Gunakan daftar duplikasi dari Fase 0. Untuk setiap duplikasi:

1. Tentukan implementasi kanonik.
2. Pindahkan caller ke kanonik.
3. Tambah test kompatibilitas.
4. Hapus/mark legacy hanya setelah test lulus.

Jangan hapus modul legacy hanya karena namanya lama; hapus karena tidak dipakai
dan sudah ada pengganti yang teruji.

## 6. Deliverable

- Semua Pilar 9–16 terhubung di runtime.
- Duplikasi kritis dikonsolidasi.
- Dokumen arsitektur diperbarui:
  - `docs/architecture/chickxel-extension/CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`
  - `docs/architecture/chickxel-extension/CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md`
  - `AGENTS.md` / `docs/agents/*` (status arsitektur terbaru bila ada perubahan)
  - index fase ini tetap valid.
- AGENTS/blueprint reference diperbarui.
- Gate verifikasi dan benchmark subset lulus.

## 7. Acceptance criteria

- [ ] Semua Pilar 9–16 punya implementasi terhubung, bukan modul yatim.
- [ ] Tidak ada gap kritis yang diketahui tanpa ticket/risiko terdokumentasi.
- [ ] Duplikasi utama terdokumentasi dan dikonsolidasi/diputuskan.
- [ ] Dokumen arsitektur mutakhir dan konsisten dengan kode.
- [ ] Gate yang relevan lulus; yang tidak dijalankan punya alasan.
- [ ] Benchmark subset Pilar 16 lulus atau punya baseline + gap yang jelas.
- [ ] Jawaban/artefak AI bisa ditelusuri dari prompt sampai commit.

## 8. Failure cases

| Kasus | Penanganan |
|---|---|
| Modul ada tapi tidak terpakai | sambungkan atau hapus setelah bukti; jangan klaim selesai |
| Dokumen bertentangan dengan kode | perbarui dokumen atau kode; pilih satu sumber kebenaran |
| Gate gagal karena worktree kotor | pisahkan perubahan; jangan sembunyikan |
| Benchmark flakey | tandai flaky, pisahkan deterministik/subjektif |
| Regression setelah integrasi | rollback/fix sebelum merge; catat di report |

## 9. Rencana pengujian

Gate minimum (sesuaikan dengan worktree bersih):

```powershell
cargo check --workspace --tests
cargo test -p aetheria-engine --lib
npm run test:fast -- --allow-dirty   # hanya bila aman
```

Tambahan:

- Smoke benchmark AI E2E (1 positif + 1 negatif).
- Verifikasi manual artefak: snapshot, plan, tool calls, capture, eval, tx report.
- Cek dokumen: semua path/link di indeks fase valid.

## 10. Checklist eksekusi

- [ ] Kumpulkan status Fase 0–7.
- [ ] Verifikasi alur end-to-end kanonik.
- [ ] Konsolidasi duplikasi kritis.
- [ ] Perbarui dokumen arsitektur dan AGENTS references.
- [ ] Jalankan gate dan benchmark subset.
- [ ] Tulis implementation report.
- [ ] Catat gap residual dan risiko.
- [ ] Commit terisolasi; jangan stage file rig kotor.

## 11. Risiko

- **"Integrasi" jadi hanya dokumen.** Wajib bukti runtime/gate.
- **Menghapus legacy terlalu cepat.** Pastikan caller dan test.
- **Dokumen usang bertahan.** Tandai status atau hapus dengan referensi.
- **Gate hijau parsial diklaim total.** Laporkan apa yang dijalankan dan tidak.
