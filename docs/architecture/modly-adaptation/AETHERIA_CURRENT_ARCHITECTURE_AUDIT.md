# Audit Arsitektur Aetheria Saat Ini

**Jenis:** source audit terbatas pada source yang dibaca dan pencarian nama path. **Baseline Git HEAD:** `5391fd295f8d58feeccc2af6d13e6c59e5a82e79`. Tree memiliki banyak perubahan tracked/untracked saat pemeriksaan; baseline commit tidak memuat perubahan tersebut. Periksa ulang semua fakta sebelum memakai dokumen ini untuk implementasi.

## 1. Provider dan AI

**Bukti:** `core/aetheria-engine/src/provider/catalog.rs::build_catalog()` membaca konfigurasi provider/model dan membangun catalog. Direktori `core/aetheria-engine/src/provider/` memuat `config.rs`, `protocol_adapters.rs`, local CLI modules, OAuth/cloud management, dan lainnya. Image generation/tool path belum ditelusuri end-to-end pada audit ini; jangan menyimpulkan output image request menjadi structured planner output.

**Bukti tambahan:** `core/aetheria-engine/src/session/agent_turn/vision.rs` memproses attachments/media dan vision images; `provider/protocol_adapters.rs` membangun tool schemas. Pencarian provider untuk `response_format`, `json_schema`, atau structured response tidak menemukan kontrak generik di folder itu.

**Status:** vision/media processing dan provider catalog/adapter infrastructure tersedia. Schema-constrained task-intent JSON → native engine handoff lintas provider belum terbukti. Tool function schemas bukan bukti structured task planning.

## 2. Tool dispatch dan workflow

**Bukti:** `core/aetheria-engine/src/tool/catalog.rs::build_tool_definitions()` menyusun definisi LLM tool. Namun `core/aetheria-engine/src/tool/capability.rs::capability_catalog()` menurunkan `ToolCapability` langsung dari definisi itu, termasuk domain, permissions, preconditions, side effects, reversibility, cancellability, input/output schema, dan error conditions. `validate_tool_call()` serta `validate_tool_call_for_profile()` memeriksa scope/profile, izin, preconditions, required parameters, primitive types, dan context; `normalize_tool_result()` membentuk `ToolResult`; skill selection/manifests dan execution audit juga berada di modul tersebut. `mcp/protocol.rs` serta `session/agent_turn/tool_batch.rs` memakai validasi capability.

**Bukti workflow:** `session/agent_turn/plan.rs::TaskPlan`/`TaskNode` menyatakan dependencies; `validate_task_plan()` memeriksa duplicate/missing/cyclic dependencies dan menghitung topological waves. `plan_executor.rs::PlanExecutor` menyediakan lifecycle states, clarification blocking, budget, ready-node selection, retries, `step_wave()` yang menjalankan tool call nyata, dan tasks-view sync. `runner.rs` menghubungkan executor ke agent turn. `step_wave()` mengiterasi ready nodes secara serial; jangan menyimpulkan eksekusi paralel aktual dari topological waves/komentar readiness. Ini bukan hanya domain pipeline commands.

**Status:** capability metadata/validation dan reusable agent task-plan DAG executor tersedia pada baseline. Batas yang masih perlu diaudit: capability catalog diturunkan dari LLM tool definitions, bukan katalog semua native engine APIs; validasi primitive/schema tidak tampak sebagai validator JSON Schema penuh; executor adalah plan/tool orchestration agent turn, bukan bukti graph editor visual atau workflow arbitrary artifact types. Ganti klaim sebelumnya tentang capability registry generik/workflow DAG yang belum ditemukan.

## 3. Character geometry, scene, rigging

**Bukti:** `core/aetheria-rig/src/character_blueprint.rs` mendefinisikan `CharacterBlueprintSpec`, `BlueprintPartSpec`, validation, serta compiler; menggunakan sculpt/vector geometry, modifiers, decal paint, skeleton, auto-weight dan skinning. `scene.rs` memegang cache glTF dan compiled blueprints. `gltf_model.rs`, `gltf_actor.rs`, `auto_weight.rs`, `auto_rig_hull.rs`, `universal_motion.rs`, dan renderer ada dalam crate.

**Status:** character construction dan rig/motion domain code sudah substansial. Ini bukan bukti image-to-editable-3D automatic reconstruction setara image-to-3D model generative. Blueprint yang diproses engine internal berbeda dari inferensi bentuk lengkap dari satu gambar.

## 4. Motion QA / validation

**Bukti:** `motion_qa.rs::evaluate_motion_qa_gate()` dan `evaluate_rig_qa_gate()` memberi shortlist report dengan `requires_visual_review: true`; disclaimer menyebut numeric pass tetap butuh pemeriksaan visual.

**Status:** ada sistem metrik dan gate shortlist tertentu; jangan mengartikan pass sebagai approval visual/produksi.

## 5. Asset isolation & filesystem

**Bukti:** engine memiliki `tool/path_guard.rs::resolve_isolated_path()` dan `resolve_writable_isolated_path()`; pipeline commands memanggil `contains_path`. Repo AGENTS mewajibkan `contains_path` serta `resolve_isolated_path` untuk isolasi workspace. Perubahan aktif saat audit mengubah path asset manifest, tetapi bukan bagian HEAD baseline.

**Status:** ada fondasi isolasi path pada tool boundary; tiap jalur filesystem tetap perlu audit symlink/canonicalization dan race conditions. Implementasi working-tree yang belum commit tidak diklaim sebagai baseline.

## 6. Tabel status per domain

| Domain | Status berdasar bukti lokal | Bukti / batas |
|---|---|---|
| Provider AI | Tersedia sebagian | `provider/catalog.rs`, `config.rs`, `protocol_adapters.rs`, `agent_turn/vision.rs`; task-intent structured output + execution belum dilacak end-to-end |
| Tool capability / dispatch | Tersedia | `tool/capability.rs::capability_catalog`, validation, result normalization, audit; catalog turunan LLM tools, bukan semua native APIs |
| Native geometry | Tersedia sebagian/substansial | `character_blueprint.rs`, `sculpt25d.rs`, `vector2d.rs`; bukan general image-to-3D |
| Character construction | Tersedia | blueprint/parts/compiler, scene integration; visual quality/task coverage perlu runtime test |
| Rigging/weight | Tersedia sebagian | auto-weight, auto-rig hull, skeleton; bukan guarantee automatic rig untuk topology arbitrary |
| Animation/simulation | Tersedia | motion, universal motion, physics modules; masing-masing perlu contract audit |
| Processing | Tersedia sebagian | modifiers dan berbagai glTF/mesh modules; belum satu operation registry universal ditemukan |
| Agent task-plan orchestration | Tersedia | `plan.rs::validate_task_plan`, `plan_executor.rs::PlanExecutor`, `runner.rs`; tidak membuktikan visual workflow graph/editor atau artifact-typed arbitrary DAG |
| Asset manager | Tersedia sebagian | workspace paths, manifests, scene assets, studio tools; butuh inventory contract lintas asset types |
| Studio visualization | Tersedia | `RigRenderer`, scene, engine/studio integration; E2E editor workflow belum diverifikasi |

## 7. Test evidence dan batas audit

**Test source ditemukan:** `tool/capability.rs` memiliki `#[cfg(test)]` suite untuk capability/validation; `session/agent_turn/plan.rs` memuat tests untuk plan validation; `plan_executor.rs` memuat async tests untuk prepare/step wave/failure/budget. Ini bukti adanya test coverage pada source, bukan klaim semua test lulus.

**Perintah terarah:** `cargo test -p aetheria-engine tool::capability::tests --lib`; untuk plan/executor gunakan `cargo test -p aetheria-engine session::agent_turn::plan --lib` dan `cargo test -p aetheria-engine session::agent_turn::plan_executor --lib` secara serial. Cargo build hanya mewakili working tree saat dijalankan; perubahan lokal Rust aktif dapat memengaruhi hasil.

- Audit dilakukan dari checkout lokal, bukan fetch commit Aetheria remote terbaru. HEAD tercatat; repo punya dirty changes yang tidak boleh tercampur dengan baseline.
- Path yang ada pada rencana awal mungkin berubah; bukti di sini mencantumkan path yang ditemukan lokal.
- Tidak ada full traversal semua crate, provider live tests, Playwright/visual regression, atau benchmark.
- Jangan membuat capability registry atau task-plan executor kedua. Periksa kebutuhan menambah metadata existing `ToolCapability` dan batas `TaskPlan`/`PlanExecutor` hanya setelah consumer konkret dan contract tests ditetapkan.
