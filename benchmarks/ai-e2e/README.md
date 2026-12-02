# Aetheria AI End-to-End Benchmark Suite (Pilar 16)

Suite regresi deterministik untuk memverifikasi keseluruhan pipeline Pilar 9–16:

- **Context Engine (Pilar 9):** `build_project_context`, `retrieve_context`, `validate_freshness`
- **Capability & Skill (Pilar 10 & 12):** `select_skills`, `validate_tool_call`, `McpScope` enforcement
- **Planner & Executor (Pilar 11):** `synthesize_intent`, `build_deterministic_plan`, `validate_task_plan`, `PlanExecutor`
- **Visual Eval & Bounded Correction (Pilar 13):** `evaluate_preview_payload`, `plan_correction`
- **Transactions & History (Pilar 14):** `AiTurnTransaction`, selective checkpoint, group `undo_last_turn` / `redo_last_turn`
- **Visual Knowledge (Pilar 15):** `add_reference` SHA-256 deduplication, `search_references` weighted ranking, stale/empty negative handling

## Cara Menjalankan

```powershell
cargo test -p aetheria-engine --lib ai_benchmark -- --nocapture
# atau lewat runner helper:
node scripts/run-ai-e2e-benchmark.mjs
```

## Daftar 12 Skenario (`scenarios/01.json` – `12.json`)

| ID | Jenis | Fokus Pengujian |
|---|---|---|
| `01-single-asset` | Positif | Pembuatan 1 aset + konteks + evaluasi visual dasar |
| `02-multi-beat-motion` | Positif | Rencana multi-beat motion + multi-frame visual variance |
| `03-rig-and-motion` | Positif | Koherensi skill & plan domain `Rig` + `Motion` |
| `04-camera-and-lighting` | Positif | Koherensi skill & plan domain `Camera` + `Composition` |
| `05-audio-sync` | Positif | Rencana sinkronisasi audio timeline (`Audio` + `Timeline`) |
| `06-full-film-pipeline` | Positif | Alur penuh Pilar 9–15: context -> skills -> DAG -> tx -> eval -> ref |
| `07-self-correction-visual` | Positif | Evaluasi `Warn`/`Fail` memicu `plan_correction` terarah dan berhenti saat `Pass`/batas |
| `08-edit-and-undo` | Positif | Transaksi multi-file + group undo + group redo memulihkan workspace persis |
| `09-reference-search` | Positif | Deduplikasi SHA-256 + pencarian gabungan teks & visual (`0.65/0.35`) |
| `10-negative-out-of-scope` | Negatif | `validate_tool_call` menolak mutasi dalam scope `mcp-readonly` |
| `11-negative-path-escape` | Negatif | `resolve_isolated_path` / `add_reference` menolak `../outside` path traversal |
| `12-negative-invalid-ref` | Negatif | Referensi hilang ditandai `stale: true`; kueri tak cocok mengembalikan list kosong |
