# Roadmap Implementasi Adaptasi Modly

**Status:** proposal, bukan pekerjaan yang sudah dijadwalkan atau disetujui. Source audit telah mengonfirmasi capability catalog dan task-plan DAG existing; fase 0 tersisa untuk mempersempit gap yang benar-benar belum ditangani, bukan menemukan ulang atau mengganti subsistem tersebut. Semua path perubahan contoh; final path diputuskan dari audit source saat implementasi.

| Fase | Tujuan dan deliverable | Kandidat file | Dependensi | Risiko | Kriteria selesai / test |
|---|---|---|---|---|---|
| 0 — Audit & kontrak | Rebase audit ke clean HEAD; trace provider image→LLM→tool→engine; audit metadata/validator, task plan executor, job history, permissions, scene writes. Pilih satu use case aktual. | Dokumentasi ini; `provider/*`, `tool/capability.rs`, `tool/catalog.rs`, `session/agent_turn/plan.rs`, `plan_executor.rs`, `runner.rs`, `character_blueprint.rs`, `scene_assets.rs`, `rig_studio.rs` | Tidak ada | Audit stale/dirty tree menyamarkan fakta | Baseline + citations; end-to-end flow dan unresolved; belum ada kode |
| 1 — Tutup gap kontrak terbukti | Tambah hanya metadata/validation yang hilang di `ToolCapability` existing atau tool schemas existing; capability catalog saat ini sudah diturunkan dari `build_tool_definitions()`. | Existing `core/aetheria-engine/src/tool/capability.rs`, `catalog.rs` | Fase 0 | Registry duplikat, schema validator parsial disalahanggap penuh | Regression tests untuk gap konkret; existing capability tests tetap lulus; catalog tetap konsisten dengan tool definitions |
| 2 — Boundary validation | Audit/kuatkan schema validation, capability allowlist, bounds, workspace-relative inputs, permissions/preconditions pada boundary yang benar. | Existing `tool_batch.rs`, `capability.rs`, MCP protocol and path guard | Fase 1 | LLM output dianggap trusted; path traversal/symlink/race | Tests malformed/unknown fields, bounds, unauthorized, symlink/junction escape; pastikan reject sebelum dispatch |
| 3 — Single native use case | End-to-end use case berbasis kebutuhan terkonfirmasi, misalnya `character blueprint → validate → compile → scene preview` lewat compiler existing. Vision optional, bukan blocker. | Existing blueprint/studio/scene tool path, tests fixture setelah trace | Fase 0–2 | Klaim image reconstruction padahal hanya blueprint assembly | Integration test engine nyata tanpa mock; malformed input ditolak; artifact dibaca scene renderer; human review tetap |
| 4 — Run lifecycle (hanya bila gap terbukti) | Reconcile `PlanExecutor`, tool audit, tasks view, domain job ledgers. Tambahkan provenance/recovery hanya pada lifecycle yang kurang. | Existing session/agent-turn/task/job modules | Fase 3 | State duplication, retry menghasilkan output ganda | Restart/recovery/cancel tests pada selected flow; idempotency/retry contract; output tidak hilang saat gagal |
| 5 — Workflow extension (hanya bila gap terbukti) | Reuse `TaskPlan` DAG validation/execution; extend task artifacts/persistence only for demonstrated requirement. Modly-style visual graph/editor separate optional product decision. | `session/agent_turn/plan.rs`, `plan_executor.rs`, existing studio UI only if requested | Fase 3–4 | Parallel DAG implementation, duplicate scheduler/editor | Tests ordering, failed predecessor, cancellation, artifact validation; no second executor; visual editor stays out absent explicit scope |
| 6 — External adapter (optional) | Extension protocol untuk model/processor eksternal hanya jika native capability gap terukur. | Isolated adapter crate/process + install UX (proposal; no path committed) | Fase 0 threat model + Fase 1–5 stable | Remote code execution, supply-chain, resource exhaustion | User confirmation, allowlist/provenance, workspace isolation, timeout/cancel/crash tests; security review sebelum release |
| 7 — Benchmark & rollout | Ukur latency, memory, failure rate, artifact validity, regressions untuk target use case. | `core/aetheria-rig` tests + benchmark fixture location setelah repo map | Fase 3+ | Metrik numerik mengklaim kualitas visual | Deterministic tests, visual review protocol, baseline/threshold per task, CI gate; hasil dan baseline commit tercatat |

## Dependency graph

```text
Fase 0 → Fase 1 → Fase 2 → Fase 3 → Fase 4 (jika perlu) → Fase 5 (jika perlu) → Fase 7
                                                └────── optional Fase 6 setelah security design
```

## Prinsip implementasi

- Jalankan `cargo check --workspace --tests` sebelum gate penuh sesuai `AGENTS.md`; cargo command serial, tree Rust dibekukan saat build.
- Satu batch fokus 1–2 topik. Uji crate terkait sebelum beralih. Jalankan `npm run test:fast` sekali pada akhir tree beku bila perubahan menyentuh gate repo.
- Jangan edit `Cargo.toml` atau tambahkan dependency kecuali audit membuktikan perlu.
- Tidak memakai Modly code sebagai drop-in. Tests membuktikan perilaku Aetheria, bukan menyalin implementation.
- Tiap fase tetap proposal sampai kriteria diuji pada commit yang disebutkan.
