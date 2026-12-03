# Riset Modly dan Adaptasi Arsitektur Aetheria

**Status:** audit + implementasi Fase 0–5 dan Fase 7 pada engine. `mesh_process` (MVP, batasan tercatat di [pemetaan](MODLY_TO_AETHERIA_MAPPING.md)) menjadi use case native pertama; boundary validation, lifecycle `TaskPlan`/`PlanExecutor`, dan benchmark regresi memakai subsistem Aetheria yang sudah ada tanpa registry/DAG kedua. Fase 6 (external adapter) sengaja ditunda karena belum ada capability gap terukur. Audit source Aetheria mengacu pada `5391fd295f8d58feeccc2af6d13e6c59e5a82e79`; working tree saat audit memiliki banyak perubahan aktif yang belum ter-commit.

Folder ini menyusun riset Modly menjadi audit upstream, audit source Aetheria, pemetaan, target architecture, dan roadmap, mengikuti pola navigasi [`chickxel-extension`](../chickxel-extension/README.md). Dokumen riset awal di root sudah dihapus sesuai permintaan; bukti dan rekomendasi yang terverifikasi dipertahankan di dokumen ini.

## Urutan baca

1. [Audit Modly](MODLY_ARCHITECTURE_AUDIT.md) — fakta source upstream dan batasnya.
2. [Audit Aetheria](AETHERIA_CURRENT_ARCHITECTURE_AUDIT.md) — bukti kode lokal, status parsial, serta hal yang belum dibuktikan.
3. [Pemetaan](MODLY_TO_AETHERIA_MAPPING.md) — konsep upstream dibandingkan sistem lokal.
4. [Arsitektur target](AETHERIA_TARGET_ARCHITECTURE.md) — kontrak target; prinsip sudah diterapkan, detail diagram tetap proposal.
5. [Roadmap](AETHERIA_IMPLEMENTATION_ROADMAP.md) — urutan berdasarkan dependensi dan acceptance criteria.

## Metode dan batas bukti

- Modly: inspeksi README, tree GitHub, dan source `api/runner.py`, `api/services/generator_registry.py`, `api/main.py`, agent/workflow routes, serta image/mesh operation registries pada commit upstream di bawah.
- Aetheria: pencarian dan pembacaan source repo lokal pada baseline di atas. File yang tidak ditemukan dengan pencarian terbatas dinyatakan belum ditemukan, bukan bukti fitur tidak ada.
- Label **Fakta** merujuk source; **Interpretasi** menjelaskan konsekuensi arsitektur; **Proposal** bukan klaim implementasi.
- Audit ini tidak menjalankan Modly atau E2E Aetheria. Tidak menguji kualitas mesh, provider live, runtime extension, maupun workflow UI.
- Jangan menyalin source Modly. Gunakan pola dan kontrak secara clean-room. Modly menyatakan MIT; Aetheria tetap mengikuti lisensi dan atribusi root project.

## Baseline upstream

- Repo: <https://github.com/lightningpixel/modly>
- Branch `main` tree SHA yang diamati: `ac9baa5068332c125b2a9cd3fc565ece967ad337`
- Gunakan permalink commit, bukan `main`, untuk temuan kode:
  `https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/<path>`
- README menyebut desktop local-AI image-to-3D; app memisahkan Electron, React UI, FastAPI backend, dan extension Python. Mesh processing juga punya operasi built-in; bukan seluruh kerja dilakukan model.

## Ringkasan keputusan

Modly berguna sebagai bukti pola **manifest + registry + typed execution boundary + subprocess + workflow graph + history**. Aetheria sudah memiliki `ToolCapability` catalog/validation, skills/audit, serta `TaskPlan` DAG dan `PlanExecutor`; batasnya: catalog diturunkan dari LLM tool definitions dan executor adalah agent-plan flow, bukan otomatis plugin registry atau visual workflow product. Rekomendasi: reuse dan audit batas sistem existing; jangan bangun duplikat atau adopsi extension runtime Python tanpa use case.

## Status implementasi per fase

| Fase | Status | Bukti terverifikasi |
|---|---|---|
| 0 — Audit & kontrak | Selesai | Audit source + pemetaan di folder ini; baseline SHA `5391fd2…` |
| 1 — Gap kontrak | Selesai | `capability_catalog()` tetap dari `build_tool_definitions()`; seluruh tool `catalog.rs` punya klasifikasi domain/permission/side-effect eksplisit (termasuk `plugin_*`, `register/delete_motion_style`, `todowrite`, `manage_operational_tasks`, `task`) |
| 2 — Boundary validation | Selesai | `validate_schema_value` menangani `oneOf/anyOf`, `enum`, `minimum/maximum`, `minLength/maxLength`, `minItems/maxItems`, `additionalProperties:false`, finite number; error terstruktur `structuredContent` di MCP; `resolve_lexical_or_canonical` menolak symlink unresolved |
| 3 — Use case native | Selesai | `mesh_process` end-to-end (unit + E2E MCP) + jalur blueprint/studio/asset existing; `cargo test -p aetheria-engine --lib` |
| 4 — Run lifecycle | Selesai | `PlanExecutor` menolak eksekusi setelah `Completed/Failed/Cancelled`, `cancel()` menyinkronkan `.aetheria/tasks.json`, artifact per node tercatat, transaksi turn tetap sumber history |
| 5 — Workflow extension | Selesai | `validate_task_plan` menolak artifact path absolut/`..`; tidak ada executor DAG kedua; editor graph tetap di luar scope |
| 6 — External adapter | Ditunda (keputusan) | Belum ada capability gap eksternal terukur; `plugin_install` sudah menangani skill/plugin agent. Adapter model/proses eksternal butuh threat model + security review sebelum dibuat |
| 7 — Benchmark & rollout | Selesai | `benchmarks/ai-e2e` 12 skenario deterministik (`cargo test -p aetheria-engine --lib ai_benchmark`, 2/2 lulus); `compare_with_baseline` mendeteksi regresi; CI menjalankan `cargo test --workspace` |

**Batas verifikasi:** `cargo test -p aetheria-engine --lib` lulus kecuali satu test `rig_blueprint_cmds::sheet_ingest_and_multiview_compare_e2e_twice_and_failure_paths` milik perubahan working-tree yang tidak terkait (ambang IoU 0.96 vs hasil 0.927). Test crate `aetheria-rig` juga masih gagal dikompilasi pada file working-tree yang tidak terkait; keduanya tidak diubah di sini.

