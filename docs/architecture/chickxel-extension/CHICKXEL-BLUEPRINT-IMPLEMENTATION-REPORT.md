# Chickxel Extension Blueprint (Pilar 9–16) — Implementation Report

> **Target Branch:** `main`  
> **Code Baseline Investigated:** `6a1d09e`  
> **Verified Implementation Head (Kode Runtime):** `3278461`  
> **Lisensi:** Tetap `GPL-3.0-or-later`  
> **Dokumen Induk:** [`AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md) · [`README.md`](README.md) · [`CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`](CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md)

---

## 1. Ringkasan Eksekutif Per Fase (Fase 0 – Fase 8)

Seluruh fase pada [`docs/architecture/chickxel-extension/`](README.md) selesai diimplementasikan sesuai urutan dependensi aman (`0 -> 1 -> 2 -> 5 -> 3 -> 4 -> 6 -> 7 -> 8`), disambungkan ke alur runtime kanonik (`context -> skill/tool -> planner -> execution -> transaction -> visual eval/correction -> reference search -> benchmark`), dan diverifikasi pada commit kode **`3278461`**.

| Fase | Pilar | Ringkasan Implementasi Utama | Commit |
|---|---|---|---|
| **Fase 0** | Audit Baseline | Audit baseline & pemetaan gap Pilar 9–16 pada `6a1d09e` | `6e1a455` |
| **Fase 1** | Pilar 9 (Project Context) | `project_context.rs` (`ProjectContextSnapshot`, `ContextQuery`, `retrieve_context`, `validate_freshness`, `compute_workspace_revision`), tool `get_project_context`, injeksi ringkas system prompt | `426ed3c` |
| **Fase 2** | Pilar 10 & 12 (Instruksi, Skill & Kontrak Tool) | `tool/capability.rs` (`ToolCapability`, `SkillManifest`, `select_skills`, `validate_tool_call`, `normalize_tool_result`, `ToolAudit`), enforcement `mcp/protocol.rs`, injeksi `<domain_skills>` | `27e96f2` |
| **Fase 5** | Pilar 14 (Transaksi & Riwayat) | `session/agent_turn/transaction.rs` (`AiTurnTransaction`, checkpoint selektif, rollback, group `undo_last_turn`/`redo_last_turn`), `TurnTxGuard` di `runner.rs`, aksi `tx_history`/`tx_undo`/`tx_redo` di `tool/snapshot.rs` | `006f9ba` |
| **Fase 3** | Pilar 11 (Planner DAG & Executor) | `session/agent_turn/plan.rs` (`Intent`, `TaskPlan`, DAG topological validator) & `plan_executor.rs` (`PlanState`, `PlanExecutor`, bounded recovery, budget limits, `.aetheria/tasks.json` view sync) | `a491e73` |
| **Fase 4** | Pilar 13 (Evaluasi Visual & Loop Koreksi) | `studio/visual_eval.rs` (`VisualEvaluation`, `CorrectionPolicy`, `evaluate_preview_payload`, `plan_correction`) dan integrasi ke `tool/preview_film.rs` | `df3f010` |
| **Fase 6** | Pilar 15 (Visual Knowledge & Pencarian Referensi) | Schema library referensi v2 + deduplikasi SHA-256 + back-compat array lama (`tool/reference_management.rs`), unified weighted search `0.65 * text + 0.35 * visual` (`tool/reference_search.rs`, tool `search_references`), profil peran, alias, & domain kapabilitas | `90dc8c9` |
| **Fase 7** | Pilar 16 (Benchmark AI End-to-End) | 12 skenario deterministik positif & negatif (`benchmarks/ai-e2e/scenarios/01.json`–`12.json`), runner & baseline regression diff (`studio/ai_benchmark.rs`), serta CLI wrapper `scripts/run-ai-e2e-benchmark.mjs` | `3b4a5f0` |
| **Fase 8** | Integrasi Penuh & Verifikasi Gate | Tes integrasi E2E lintas Pilar 9–16 (`core/aetheria-engine/tests/chickxel_pilar9_16_integration.rs`), optimasi `compute_workspace_revision` (lewati direktori snapshot `.aetheria/tx`/`baseline` & hashing biner berulang), fallback scene `film.json` parsial, penyelarasan skill/eval, & lolos penuh `npm run test:fast` | `3278461` |

---

## 2. Alur End-to-End Kanonik Terverifikasi

```text
User prompt
  -> build_project_context + retrieve_context + validate_freshness (Pilar 9)
  -> select_skills + capability_catalog + validate_tool_call + McpScope (Pilar 10 & 12)
  -> synthesize_intent + build_deterministic_plan + validate_task_plan + PlanExecutor (Pilar 11)
  -> AiTurnTransaction::begin + selective checkpoint (Pilar 14)
  -> execute tool calls / snapshot tx_history, tx_undo, tx_redo (Pilar 12 & 14)
  -> capture + evaluate_preview_payload + bounded plan_correction (Pilar 13)
  -> add_reference (SHA-256 dedup) + search_references (Pilar 15)
  -> 12-scenario AI E2E benchmark suite & baseline diff (Pilar 16)
```

---

## 3. Hasil Verifikasi Gate (Observed on Commit `3278461`)

Seluruh perintah dijalankan pada working tree bersih di commit `3278461` setelah penyuntingan kode selesai:

| Perintah | Hasil Observasi | Detail / Cakupan |
|---|---|---|
| `node scripts/run-ai-e2e-benchmark.mjs` | **PASS** (`exit 0`) | 12 skenario di `benchmarks/ai-e2e/scenarios/` ditemukan; `2 passed; 0 failed` (`all_12_ai_e2e_benchmark_scenarios_pass_end_to_end`, `baseline_diff_detects_regression_when_scenario_drops`) dalam `0.55s` |
| `cargo test -p aetheria-engine --test chickxel_pilar9_16_integration` | **PASS** (`exit 0`) | `1 passed; 0 failed` (`chickxel_pilar9_to_16_end_to_end_canonical_flow`) dalam `0.23s` |
| `npm run test:fast` | **GATE LULUS** (`TOTAL 784.2s`) | Menjalankan Fase 1 + Fase 2 lengkap pada commit `3278461`: |
| ├─ `node-test-gate-plan.test.mjs` | **PASS** (`0.4s`) | `6/6` tests passed |
| ├─ `cargo test --workspace` (`cargo-workspace`) | **PASS** (`590.4s`) | `aetheria_desktop_lib`: `5 passed; 0 failed`<br>`aetheria_engine` lib: `423 passed; 0 failed; 1 ignored` (`test_voice_preset_live_tts_synthesis` — perlu Python edge-tts + jaringan)<br>`chickxel_pilar9_16_integration`: `1 passed; 0 failed`<br>`aetheria_motion` lib + integration (`contract_and_examples`): `13 + 2 passed; 0 failed`<br>`aetheria_rig` lib + semua test biner (`gltf_mtoon_test`, `m1..m6`, `physics_gate`): `117 + 1 + 2 + 5 + 1 + 2 + 2 + 3 + 3 + 2 + 1 + 6` (`145 passed; 0 failed`) |
| ├─ `vitest` | **PASS** (`33.4s`) | `40` test files, `151` tests passed |
| ├─ `typecheck` (`tsc -b`) | **PASS** (`56.8s`) | `0` TypeScript errors |
| ├─ `build-engine` | **PASS** (`157.6s`) | `aetheria-engine` dev binary compiled |
| ├─ `social-e2e-1` & `social-e2e-2` | **PASS** (`3.7s`, `1.3s`) | Kedua suite mencetak `SOCIAL_SCHEDULER_E2E_PASSED` |
| ├─ `visual-regression` | **PASS** (`14.6s`) | `M6_VISUAL_REGRESSION_PERMANENT_SUITE_OK (8 scenes)` + Chromium (`rustBenchmarks: 8, webBenchmarks: 6, ok: true`) |
| └─ `vite-build` | **PASS** (`193.8s`) | `2216 modules transformed`, production bundle berhasil dibangun |

---

## 4. Konsolidasi Duplikasi & Risiko Residual

- **Duplikasi Fase 0 ([`CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md`](CHICKXEL-BLUEPRINT-GAP-ANALYSIS.md)):**
  - `tool/todo.rs` (`todowrite`) vs `tool/tasks.rs` (`manage_operational_tasks`): tetap dipisah secara semantik; orkestrator DAG baru (`plan_executor.rs`) memproyeksikan status ke view `.aetheria/tasks.json` tanpa membuat store ke-3.
  - `tool/snapshot.rs` vs `studio/fidelity_guard.rs`: transaksi atomik (`transaction.rs`) terintegrasi melalui aksi eksplisit `tx_history`/`tx_undo`/`tx_redo` pada `snapshot.rs` tanpa memecah proteksi rollback scene pada `fidelity_guard.rs`.
  - Agregasi informasi proyek (`film_state.rs`, `film_inspector.rs`, `project_registry.rs`): digabungkan secara *read-only* oleh `ProjectContextSnapshot`, termasuk fallback pembacaan `scenes` dari `film.json` parsial bila `index.html` belum dibuat.
- **Batasan / Residual yang Diketahui:**
  - `engine_endpoints::tests::test_voice_preset_live_tts_synthesis` tetap berstatus `ignored` dalam unit test engine karena membutuhkan runtime Python `edge-tts` dan akses jaringan eksternal.
  - Evaluasi visual non-vision (`vision_available: false`) secara desain menjaga verdit `Uncertain` jika ada kriteria bertipe `EvalMethod::Vision` yang tidak punya skor deterministik/compare; skenario `ai_benchmark` dan `chickxel_pilar9_16_integration` menjalankan mode `vision_available: true` hanya setelah membuktikan `EvalVerdict::Fail` -> `plan_correction` -> frame bergerak distinct.
  - Build `--release` (`tauri:build`, `bundle:prepare`) sengaja tidak dijalankan sesuai aturan efisiensi [`AGENTS.md`](../../../AGENTS.md).
