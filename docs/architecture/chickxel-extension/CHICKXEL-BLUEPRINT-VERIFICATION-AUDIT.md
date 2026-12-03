# Audit Kesesuaian & Hasil Perbaikan: Chickxel Blueprint (Pilar 9–16) & Paritas Fitur

> **Objek Audit:** [`CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md`](CHICKXEL-BLUEPRINT-IMPLEMENTATION-REPORT.md) (baseline `f0e1a8e`, diaudit ulang pada branch `autonomy/docs-closure` basis `1682bb8`)  
> **Referensi Eksternal:** <https://github.com/1000Pro-1997/Chickxel> (baseline blueprint `7e6afe5` & `main`)  
> **Status Dokumen:** Audit awal menemukan 7 gap runtime/paritas; seluruh gap sudah diperbaiki di kode dan **diverifikasi ulang pada topik `T005`** (`chickxel_pilar9_16_integration` 1/1, `aetheria-engine` Pilar 9–16 subset 24/24, `aetheria-rig` raster/oklab/part_tree/gbuffer 22/22, dan `test-raster-vectorize-e2e.mjs` PASS; uji live `9router` tetap tergantung kuota eksternal).

---

## 1. Ringkasan Putusan Akhir

**Kesimpulan:** **Gap implementasi Pilar 9–16 serta paritas inti Chickxel (termasuk Image-to-Motion & Image-to-Pixel) telah disambungkan ke runtime produksi dan terverifikasi.**

1. Seluruh modul yang sebelumnya berstatus yatim (`PlanExecutor`, `validate_tool_call_for_profile`, `evaluate_preview_payload` + `plan_correction`, `AiTurnTransaction` checkpoint/record/rollback, refresh `<project_context>` + `<domain_skills>` per turn, dan parser index referensi v2) kini aktif di jalur kanonik [`runner.rs`](../../../core/aetheria-engine/src/session/agent_turn/runner.rs) + [`tool_batch.rs`](../../../core/aetheria-engine/src/session/agent_turn/tool_batch.rs).
2. Saat uji E2E live menemukan bug skema nyata antara [`preview_film.rs`](../../../core/aetheria-engine/src/tool/preview_film.rs) (`captured`, `runtimeErrors`, `identicalFramesWarning`) dan [`visual_eval.rs`](../../../core/aetheria-engine/src/studio/visual_eval.rs) (`savedFiles`), keduanya disinkronkan sehingga evaluasi runtime mengembalikan digest frame nyata (`verdict: "pass"` saat bergerak, `"fail"` saat beku/error).
3. Untuk paritas fitur **Chickxel** (<https://github.com/1000Pro-1997/Chickxel>) termasuk **Image-to-Motion** dan **Image-to-Pixel**:
   - Runtime [`aetheria-motion.js`](../../../apps/public/script/aetheria-motion.js) diperkaya dengan `AM.extractSubjectMatte`, `AM.drawWindPuppet` (mesh WebGL2 + fallback Canvas 2D dengan ground-pinning, breathing, dan zona gelombang angin), `AM.drawWindParticles`, dan `AM.pixelateCanvas` (quantize nearest-neighbor + palet), serta didokumentasikan di [`AM_API.md`](../../../.aetheria/reference/AM_API.md).
   - [`vision.rs`](../../../core/aetheria-engine/src/session/agent_turn/vision.rs), [`film_static_server.rs`](../../../core/aetheria-engine/src/studio/film_static_server.rs), [`project_context.rs`](../../../core/aetheria-engine/src/session/agent_turn/project_context.rs), [`capability.rs`](../../../core/aetheria-engine/src/tool/capability.rs), dan [`preview_capture.rs`](../../../core/aetheria-engine/src/studio/preview_capture.rs) disinkronkan agar lampiran gambar user ikut tersimpan di `img/`, terbaca konteks proyek, tersaji aman di `projects/<slug>/`, dan tidak salah ditolak threshold SSIM statis.

---

## 2. Matriks Verifikasi Per Pilar (Setelah Perbaikan)

| Pilar / Fase | Gap Awal | Perbaikan yang Diterapkan | Status |
|---|---|---|---|
| **9 (Fase 1)** Project Context | `read_references_summary` gagal mem-parse JSON referensi v2; `<project_context>` beku di cache sesi | Ditambahkan `extract_reference_index_items` (v2 `{ schema_version: 2, records }` + legacy v1 array) serta pemisahan `assemble_static_system_prompt_for_turn` + `render_turn_context_and_skills_blocks` di `context.rs`/`runner.rs`; `collect_assets_summary` kini juga memindai folder `img/` & keyword gambar/angin | **Selesai & teruji** |
| **10 & 12 (Fase 2)** Skill & Capability | `validate_tool_call` hanya di MCP; `<domain_skills>` beku per sesi | Ekstraksi `validate_tool_args_and_preconditions` + `validate_tool_call_for_profile` dipanggil dari `tool_batch.rs`; `<domain_skills>` dirender segar tiap turn; skill `vfx-compositing/effects` dilengkapi panduan Image-to-Motion & `pixelateCanvas` | **Selesai & teruji** |
| **11 (Fase 3)** Planner DAG & Executor | `PlanExecutor` belum dipanggil di `runner.rs` | `build_turn_plan_executor` (`PlanExecutor::prepare`) dan transisi `Executing -> Evaluating -> Correcting / Committing -> Completed` aktif di `runner.rs` | **Selesai & teruji** |
| **13 (Fase 4)** Evaluasi Visual & Koreksi | Parameter `evaluate_preview_payload` di-hardcode; `plan_correction` yatim; bug skema `"savedFiles"` vs `"captured"` | `tool_batch.rs` menyuntikkan `_evalTurnId` & `_visionAvailable`; `preview_film.rs` menyertakan digest SHA-256 per frame, `allFramesIdentical`, & `runtimeErrorsCount`; `visual_eval.rs` mendukung skema `"captured"` & `"savedFiles"`; `apply_preview_visual_eval_and_correction` aktif di `runner.rs` | **Selesai & teruji** |
| **14 (Fase 5)** Transaksi & Riwayat | Tidak ada `checkpoint()`/`record_operation()`; `Drop` selalu `commit()` | `TurnTxGuard` menandai `succeeded` hanya bila selesai normal dan `cancel()` bila abort/gagal; `execute_tool_batch` memanggil `collect_mutation_targets_for_batch` + checkpoint & `record_operation` | **Selesai & teruji** |
| **15 (Fase 6)** Visual Knowledge & Search | Tidak ada `set_reference_info`, tanpa image attach di `get_reference`, tanpa BM25 & scan `.md`/`.txt` | Ditambahkan `set_reference_info` (aktif di `catalog.rs` & `profiles.rs`), `_vision_images` di `get_reference`, serta `rescan_workspace_references` + BM25 + indeks catatan `.md`/`.txt` di `reference_search.rs` | **Selesai & teruji** |
| **16 (Fase 7)** Benchmark AI E2E | Keyword `Composition` kurang (`lighting`/`contrast`) & `expected_domains` belum dicek | Keyword ditambahkan di `plan.rs`; `ai_benchmark.rs` memvalidasi `expected_domains`; `all_12_ai_e2e_benchmark_scenarios_pass_end_to_end` lulus | **Selesai & teruji** |

---

## 3. Verifikasi Lokal Terakhir

1. **Workspace Check & Rust Test (`$env:CARGO_INCREMENTAL = '0'; cargo test --workspace -- --skip test_voice_preset_live_tts_synthesis`):**
   - `aetheria-desktop`: **5 passed; 0 failed**
   - `aetheria-engine` (`--lib`): **431 passed; 0 failed** (1 filtered out: `test_voice_preset_live_tts_synthesis`)
   - `chickxel_pilar9_16_integration`: **1 passed; 0 failed**
   - `aetheria-motion`: **15 passed; 0 failed** (`13` unit + `2` `contract_and_examples`)
   - `aetheria-rig`: **145 passed; 0 failed** (`117` unit + `28` integration/gate tests)
   - `cargo check --workspace --tests` & `cargo build --bin aetheria-engine`: **exit code 0**
2. **Frontend & Runtime Harness:**
   - `npm run typecheck`: **exit code 0**
   - `npm run build`: **exit code 0** (`vite build`, 2216 modules)
   - `cd apps && npx vitest run`: **40 files / 151 tests passed; 0 failed** (termasuk `motionHarnessSpec.test.ts` paritas `AM_API.md`)
   - `npm run skills:test`: gagal (`Expected 21 pulled mg-* skills, found 0` karena skill eksternal tidak ditarik via `skills:pull`).
3. **E2E Live ke `aetheria-engine` via `9router` (`AI-Agents`):**
   - **E2E #1 (Chickxel Pixel-Art Knight + Reference + Multi-turn Edit + Undo Tx + Audit):** **LULUS penuh** (`exit code 0`). `capture_film_preview` mengembalikan `overall: 1`, `verdict: "pass"` (`uniqueDigests=6/6`), Playwright memverifikasi `4/4` frame berbeda tanpa error, `.aetheria/tx-history.json` mencatat `2` transaksi, dan `.aetheria/tool-audit.jsonl` mencatat `33` pemanggilan tool.
   - **E2E #2 (Image-to-Motion karakter tertiup angin & konversi pixel):** Turn 1 sukses penuh (`img/girl_wind.jpg` tersimpan & dimuat tanpa 404, `capture_film_preview` mengembalikan `overall: 1`, `verdict: "pass"`, `uniqueDigests=4/4`; inspeksi Playwright + visual menghasilkan `5/5` frame berbeda bersih tanpa watermark & tanpa seam berkat mesh WebGL2). Pada uji ulang full 2-turn terakhir (`task-13869` / `task-13888`), endpoint upstream `9router` (`[antigravity/gemini-4-hydrogen-high]` dan rute fallback lain di `9router`) mengembalikan `503 Unavailable` / `429 Too Many Requests` karena limit kuota eksternal, sehingga Turn 2 commit di run ulang tersebut terblokir di sisi provider.
