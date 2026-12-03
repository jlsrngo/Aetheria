# Pemetaan Modly ke Aetheria

Baseline: Modly tree SHA `ac9baa5068332c125b2a9cd3fc565ece967ad337`; Aetheria HEAD `5391fd295f8d58feeccc2af6d13e6c59e5a82e79`. Rincian bukti pada [audit Modly](MODLY_ARCHITECTURE_AUDIT.md) dan [audit Aetheria](AETHERIA_CURRENT_ARCHITECTURE_AUDIT.md).

| Konsep Modly | Bukti Modly | Padanan Aetheria | Gap / keputusan adaptasi |
|---|---|---|---|
| Model provider | `api/services/generator_registry.py`, `api/runner.py` | `core/aetheria-engine/src/provider/` | Aetheria provider catalog ada; jangan menambah model registry kedua. Adapter vision/structured result perlu dibuktikan dan dibuat provider-agnostic bila dibutuhkan. |
| Extension manifest / registry | manifest scanning, `_discover_extensions()`, `GeneratorRegistry` | `tool/catalog.rs` + `tool/capability.rs::capability_catalog()` | Aetheria sudah punya capability metadata, validation, skill selection, result normalization, audit. Itu katalog tool LLM-derived, bukan dynamic generator/plugin registry atau semua native engine APIs. Jangan menambah registry duplikat; pertimbangkan menambah coverage hanya lewat kontrak existing bila use case menuntut. |
| Isolated generator process | `ExtensionProcess`, JSON line runner | Rust engine/tool boundary dan Tauri/engine process | Python subprocess isolasi bukan kebutuhan default untuk fungsi Rust. Isolasi subprocess hanya bagi plugin eksternal yang untrusted/heavy; butuh threat model sendiri. |
| Processing operations | `MeshOpsRegistry`, `ImageOpsRegistry` | `mesh_process` tool memakai `mesh_modifiers::apply_modifiers` + GLB loader/exporter; capability via `ToolCapability` | Implementasi MVP `mesh_process` menangani geometri GLB statis tanpa tekstur dan bermaterial putih lewat modifier native. Menolak overwrite, traversal, skin/animasi dan input tak valid; output geometry-only tidak mempertahankan UV/material. Bukan generic registry untuk semua geometry APIs. |
| Workflow graph/execution | renderer graph, agent `_build_workflow_graph`, workflow runs/history | `session/agent_turn/plan.rs::TaskPlan` + `plan_executor.rs::PlanExecutor` | Reusable agent task-plan DAG, validation, execution waves, budgets/retry/state sudah ada. Gap yang tersisa: visual graph editor, artifact-typed generic graph, dan penyelarasan persistence/history; audit use case sebelum membangun lagi. |
| AI function tools | `agent.py` tool schemas dari `MeshOpsRegistry` + app client bridge | `tool/catalog.rs`, `tool/capability.rs`, agent session/tool dispatch | Sudah tersedia via schemas, capability validation, scopes/profiles, skill context, and audit. Periksa boundary gaps; expose allowlisted capability contracts, bukan source code. |
| Run status/cancel/history | `workflow_runs.py`, `run_history` | `PlanExecutor` states/budgets/retries, `.aetheria/tasks.json` view, `ToolAudit`, plus domain job ledgers | Building blocks exist but span systems; reconcile ownership/persistence/cancel behavior per use case. Jangan menciptakan ledger kedua untuk job domain yang sudah punya lifecycle. |
| Model weights/cache | `model_sources.py`, registry model dirs/variants | provider cache/asset storage | Aetheria tidak perlu Modly-specific HF semantics. Gunakan asset provenance, hashes, workspace isolation sesuai Aetheria. |
| Scene/asset output | validated typed scene input/output and workspace | `scene_assets.rs`, scene/glTF loaders, asset manifests | Pertahankan scene ownership dan canonical workspace-relative paths; buat typed artifact boundary yang netral bila pipeline menghubungkan engines. |
| Mesh repair/optimization | `api/services/mesh_ops/` | mesh modifiers, glTF processors, blueprint compile | Port perilaku secara clean-room bila algoritma mengisi gap. Jangan salin kode; ukur parity via fixtures, bukan asumsi nama fitur. |
| Character generation | Model image-to-3D plus processing | `character_blueprint.rs`, sculpt/vector, auto-rig/weight | Blueprint engine bisa membuat geometri terstruktur, tetapi satu gambar tidak otomatis menjadi blueprint valid. Vision/AI adalah perencana opsional; engine memvalidasi dan membangun subset supported. |

## Pola yang layak diadaptasi / dipertahankan

1. Pertahankan stable IDs, `ToolCapability`, validation, permission scope, result normalization, audit, dan skill manifests yang sudah ada; jangan implement ulang katalog paralel.
2. Tambah schema/version/preconditions hanya lewat evolusi kontrak existing dan saat consumer memerlukan, bukan sebagai registry kedua.
3. Pertahankan `TaskPlan` DAG validation dan `PlanExecutor` lifecycle/budget/retry; audit semantics serta persistence sebelum mengganti atau menggabungkannya dengan workflow domain-specific.
4. Bedakan planner (AI) dari executor (native algorithms). AI memilih intent dan parameter; engine tetap authority atas schema, limits, permissions, serta hasil.
5. Pisahkan capability `provider/model`, `native engine`, `processor`, `import/export`, dan `studio action`; satu capability tidak harus jadi plugin.

## Yang tidak diadopsi

- Modly GPU/VRAM residency model sebagai abstraksi global engine.
- Python venv per extension untuk semua Aetheria operations.
- Modly UI graph/data schemas atau model IDs sebagai Aetheria canonical format.
- Klaim arbitrary workflow DAG semantics tanpa inspeksi executor lengkap.
- Copy-paste MIT code. Source URLs dipakai sebagai evidence; Aetheria implementation harus clean-room dan lisensinya tetap sesuai repo.
