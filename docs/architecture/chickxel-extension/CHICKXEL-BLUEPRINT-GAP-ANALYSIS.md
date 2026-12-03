# Chickxel Extension Blueprint (Pilar 9–16) — Audit & Gap Analysis (Fase 0)

> **Baseline commit:** `6a1d09e407a1478ca043650fc36c2d938198fc1b` (`main`)
> **Status:** snapshot historis (**superseded** oleh [`CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md`](CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md) pada commit `3278461` dan [`CHICKXEL-BLUEPRINT-VERIFICATION-AUDIT.md`](CHICKXEL-BLUEPRINT-VERIFICATION-AUDIT.md)). Jangan gunakan temuan pilar "Belum" / "Parsial" di bawah sebagai status `HEAD` saat ini.
> **Worktree status saat audit:** bersih (`0` file rig kotor)
> **Dokumen rujukan:** [`docs/architecture/chickxel-extension/AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md`](AETHERIA-EKSTENSI-BLUEPRINT-CHICKXEL.md) · [`docs/architecture/chickxel-extension/FASE-0-AUDIT-GAP-ANALYSIS.md`](FASE-0-AUDIT-GAP-ANALYSIS.md)

---

## 1. Ringkasan Eksekutif

- **Commit yang diaudit:** `6a1d09e407a1478ca043650fc36c2d938198fc1b`
- **Perintah gate baseline yang dijalankan:**
  - `cargo test -p aetheria-engine --lib -- --list` → **PASS** (`403` baris output daftar unit test terkompilasi)
  - `cargo check --workspace --tests` → **PASS** (`0` error di `aetheria-engine`, `aetheria-rig`, `aetheria-motion`, dan `aetheria-desktop`)
- **Tiga gap paling berisiko:**
  1. **Baseline gap transaksi AI atomik per turn (`Pilar 14`):** [`snapshot.rs`](../../../core/aetheria-engine/src/tool/snapshot.rs#L33-L88) hanya menyediakan restore per file secara manual (`action: "restore"`), sedangkan [`turn_finalize.rs`](../../../core/aetheria-engine/src/session/agent_turn/turn_finalize.rs#L56-L110) hanya menyimpan pesan/checkpoint chat — belum ada *transaction journal / begin-commit-rollback* file workspace per turn AI sebelum koreksi otomatis berjalan.
  2. **Baseline gap konteks proyek AI (`Pilar 9`, sudah berubah sejak audit):** [`context.rs`](../../../core/aetheria-engine/src/session/agent_turn/context.rs#L17-L70) hanya merakit `<skills>`, `<plugin_rules>`, `<living_memory>`, dan `AM_API.md`, sedangkan status scene (`film_state.rs`), metadata film (`film_inspector.rs`), proyek aktif (`project_registry.rs`), dan state rig (`rig_studio.rs`) belum disatukan saat baseline audit dalam satu `ProjectContextSnapshot` berversi dan tool `get_project_context`; implementasi ditambahkan kemudian pada commit `426ed3c`.
  3. **Koreksi visual belum terikat loop evaluasi otomatis + planner DAG (`Pilar 11 & 13`):** [`preview_film.rs`](../../../core/aetheria-engine/src/tool/preview_film.rs#L7-L130) + [`preview_capture.rs`](../../../core/aetheria-engine/src/studio/preview_capture.rs#L323-L794) + [`reference_compare.rs`](../../../core/aetheria-engine/src/studio/reference_compare.rs#L716-L783) sudah menangkap/membandingkan frame, namun belum memiliki struktur laporan evaluasi standar (`pass/warn/fail`, `defectCode`, `target`) maupun engine planner/orchestrator DAG (`Pilar 11`) dengan batas iterasi terukur.
- **Urutan implementasi yang direkomendasikan:**
  1. **Fase 1** (Project Context Engine, Pilar 9)
  2. **Fase 2** (Instruksi, Skill Dinamis & Kontrak Tool, Pilar 10 + 12)
  3. **Fase 5** (Transaksi AI, Journal & Rollback Atomik, Pilar 14 — lebih awal/sejajar sebelum loop koreksi)
  4. **Fase 3** (Perencanaan & Orkestrasi DAG, Pilar 11)
  5. **Fase 4** (Evaluasi Visual & Loop Koreksi Terarah, Pilar 13)
  6. **Fase 6** (Visual Knowledge & Reference Library, Pilar 15)
  7. **Fase 7** (Benchmark AI End-to-End, Pilar 16)
  8. **Fase 8** (Integrasi akhir, pembersihan, & verifikasi penuh)

---

## 2. Matriks Gap (Pilar 9–16)

| Pilar | Kapabilitas Blueprint | Status | Bukti Sumber (`file:baris`) | Gap Konkret | Dependensi | Prioritas |
|---|---|---|---|---|---|---|
| **9** | `ProjectContextSnapshot` terpadu & tool `get_project_context` | **Sudah berubah setelah baseline; re-audit** | Baseline: `tool/film_state.rs:331-468`, `studio/film_inspector.rs:7-36`; implementasi baru: `session/agent_turn/project_context.rs`, `tool/project_context.rs` (commit `426ed3c`) | Snapshot/context tool ada setelah baseline; validasi completeness, freshness, call sites dan runtime behavior masih perlu audit terkini | — | **Re-audit** |
| **9** | Context freshness & task-scoped `ContextQuery` | **Belum diverifikasi ulang** | Baseline: `session/agent_turn/context.rs:17-70`; implementasi baru di `session/agent_turn/project_context.rs` | Klaim baseline “belum ada” bukan status `HEAD`; verifikasi revision/invalidation dan penggunaan query | 9 | **Re-audit** |
| **10** | Skill registry & domain prompt injection | **Parsial** | `tool/skill_registry.rs:8-70`, `tool/skill_manager.rs:20-80`, `session/agent_turn/context.rs:22-70` | Skill & plugin rules bisa di-scan dan difilter per prompt (`filter_and_cap_skills`), namun domain metadata, trigger rules terstruktur, dan domain instruction registry belum eksplisit | 9 | **P1** |
| **12** | Tool catalog metadata, repair & validasi terstruktur | **Parsial** | `tool/catalog.rs:62-105`, `tool/mod.rs:218-340`, `tool/profiles.rs:35-125`, `tool/tool_input_repair.rs:17-60` | 38+ tool terdaftar & diproteksi profil peran, namun belum ada metadata kapabilitas (`mutates_files`, `requires_project`, `timeout_tier`, `output_schema`) maupun validasi JSON schema argumen + error classification konsisten | 10 | **P1** |
| **11** | Planner, intent, dependency DAG & state machine | **Belum** | `tool/tasks.rs:10-69`, `tool/todo.rs:8-37`, `session/agent_turn/runner.rs:91` | Hanya ada flat `todowrite`/`manage_tasks` list tanpa dependency DAG, state machine step, retry/partial re-plan, dan pre-flight context guard | 9, 10, 12 | **P1** |
| **13** | Visual capture & compare evaluator + loop koreksi terarah | **Parsial** | `studio/preview_capture.rs:323-794`, `studio/reference_compare.rs:117-783`, `studio/fidelity_guard.rs:113-345`, `tool/preview_film.rs:7-130` | Capture keyframe + pixel/SSIM compare & rollback guard tersedia, namun belum ada evaluator terpadu berbasis kriteria, defect report terstruktur, dan bounded correction loop lintas-domain (HTML + Rig) | 9, 11, 12, 14 | **P0** |
| **14** | Transaksi AI atomik per turn, history/undo/redo, concurrency | **Parsial** | `tool/snapshot.rs:8-88`, `session/agent_turn/turn_finalize.rs:33-110` | `.aetheria/baseline` hanya backup per file tanpa transaction ID, lock revisi workspace, commit log, batch rollback multi-file, atau redo stack | 9, 12 | **P0** |
| **15** | Visual knowledge metadata, enrichment, & planner retrieval | **Parsial** | `tool/reference_management.rs:12-90`, `tool/visual_search.rs:8-26`, `studio/visual_hash.rs:97-315` | Library `.aetheria/reference-library.json` + 256-bit perceptual hash search sudah jalan, tetapi metadata gaya/warna/kategori/komponen dan pemanggilan otomatis dari planner & AI turn masih minim | 9, 11 | **P2** |
| **16** | Suite benchmark AI end-to-end terukur & regresi | **Parsial** | `benchmarks/universal-motion-suite/`, `core/aetheria-engine/src/session/agent_turn/subagent_e2e_tests.rs`, `scripts/gate-plan.mjs` | Regresi visual rig/web & gate unit/Playwright sudah ada, namun belum ada harness benchmark Pilar 16 (skenario intent → plan → mutasi → eval → rollback + metrik agregat JSON/MD) | semua | **P2** |

---

## 3. Peta Dependensi

```text
ProjectContextSnapshot (Pilar 9 / Fase 1)
   ├──► Skill & Tool Capability Contract (Pilar 10+12 / Fase 2)
   │       ├──► AI Transaction Journal & Undo (Pilar 14 / Fase 5)
   │       └──► Task Planner & DAG Orchestrator (Pilar 11 / Fase 3)
   │                   ├──► Visual Evaluation & Correction Loop (Pilar 13 / Fase 4)
   │                   └──► Reference Enrichment & Planner Retrieval (Pilar 15 / Fase 6)
   └──────────────────────────────────────────────────────────────────────────►
                                         AI E2E Benchmark Suite (Pilar 16 / Fase 7)
                                                     │
                                                     ▼
                                         Integrasi & Gate Penuh (Fase 8)
```

---

## 4. Daftar Duplikasi & Legacy yang Perlu Diperhatikan

| Path A | Path B | Perbedaan Perilaku | Mana Dipakai Runtime | Rekomendasi |
|---|---|---|---|---|
| `tool/todo.rs` (`todowrite`) | `tool/tasks.rs` (`manage_operational_tasks`) | `todo` menyimpan checklist sesi ringan; `tasks` menyimpan operational task store (`tasks_store.rs`) | Keduanya aktif di `catalog.rs:89,92` | Pertahankan pemisahan, tetapi satukan integrasi planner DAG Fase 3 pada lapisan orchestrator baru agar tidak membuat store ke-3 |
| `tool/snapshot.rs` (`.aetheria/baseline`) | `studio/fidelity_guard.rs:216` (`reconcile_per_scene_snapshots_and_rollback`) | `snapshot.rs` per-file baseline; `fidelity_guard` khusus anti-cheat rollback scene | Keduanya aktif di ruang lingkup berbeda | Bangun transaction manager Fase 5 di atas `snapshot.rs` sebagai sumber kanonik backup/restore file |
| `tool/film_state.rs` vs `studio/film_inspector.rs` | `studio/project_registry.rs` | Info proyek tersebar (registry vs film meta vs progress scene) | Semuanya aktif di runtime | Agregasikan *read-only* di `ProjectContextSnapshot` Fase 1 tanpa menduplikasi penyimpanan |

---

## 5. Urutan Implementasi Aman

1. **Fase 1** (`ProjectContextSnapshot`, query retrieval, `revision`, & tool `get_project_context`)
2. **Fase 2** (`Skill domain metadata` + `ToolCapability` metadata & validasi terstruktur di `tool/`)
3. **Fase 5** (`AiTransactionJournal`, multi-file staging/checkpoint/rollback & concurrency guard) — disiapkan sebelum koreksi otomatis
4. **Fase 3** (`PlannerIntent`, `ExecutionPlan` DAG, state machine step, & partial recovery)
5. **Fase 4** (`VisualEvaluationReport` terstruktur & bounded auto-correction loop memanfaatkan `preview_capture` + `reference_compare` + transaksi Fase 5)
6. **Fase 6** (`ReferenceMetadata` diperkaya — palet OKLab/dominant colors/tags/categories + visual search integration ke planner)
7. **Fase 7** (`Pilar 16 Benchmark Runner` — suite skenario deterministik + metrik keberhasilan/latensi/koreksi/rollback)
8. **Fase 8** (Verifikasi silang seluruh pilar, pembersihan sisa gap, dan gate penuh 1×)
