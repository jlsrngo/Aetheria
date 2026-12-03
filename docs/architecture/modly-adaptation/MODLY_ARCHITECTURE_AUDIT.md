# Audit Arsitektur Modly

**Jenis dokumen:** audit source upstream terpilih, bukan audit runtime. **Baseline:** tree `main` SHA `ac9baa5068332c125b2a9cd3fc565ece967ad337`. Path source punya permalink commit agar temuan dapat diulang.

## 1. Gambaran

**Fakta:** README dan root tree menggambarkan desktop app local-AI image-to-3D dengan Electron/UI, Python FastAPI API, extension model/proses, workflow editor, serta operasi image/mesh built-in. API bukan satu generator monolitik: router, registry, runner subprocess, operation registries, dan history punya tanggung jawab terpisah.

**Interpretasi:** Modly mengoptimalkan pipeline 3D generation tertentu dan lifecycle model weights. Aetheria menargetkan creative engine yang lebih luas; cocokkan batas tanggung jawab, bukan domain scope atau runtime stack.

## 2. Generator runtime & IPC

`api/runner.py`:
- `main()` membaca `manifest.json`, memilih node, memuat `generator.py`, mengirim `ready` berisi parameter, lalu melayani perintah `load`, `generate`, `cancel`, `unload`, `shutdown`.
- `recv()`/`send()` memakai newline-delimited JSON pada stdin/stdout; progress/done/error dikirim sebagai pesan terstruktur, stderr dipakai log terpisah menurut header.
- `decode_model_input()` mendukung legacy image bytes dan typed artifact `{kind,path}`. Typed artifact divalidasi ulang di worker melalui `revalidate_artifact_input`.
- `validate_requested_model()` mencegah request diarahkan ke node worker yang berbeda. `main()` memilih model directory eksplisit dan mengatur `MODEL_ID`, `MODEL_NODE_ID`, serta shared model dirs.
- `_ensure_model_loaded()` mencoba memulihkan worker setelah setup/inference gagal membuat model tidak loaded. Error laporan menyertakan traceback serta status loaded.
- Worker memvalidasi output scene di dalam workspace sebelum melaporkan hasil.

**Batas:** subprocess bukan bukti sandbox OS penuh. Ia punya venv/proses terpisah, tetapi source yang terlihat tetap menerima environment/path; jangan sebut isolasi keamanan kuat tanpa audit OS permissions, process tree, filesystem, dan jaringan.

## 3. Registry dan extension

`api/services/generator_registry.py`:
- `_discover_extensions()` memindai `EXTENSIONS_DIR`, membaca manifest, memvalidasi ID/folder, node IDs, model sources/weight groups/variants, lalu menyusun registry key `extension/node` atau fallback ID.
- Extension dengan venv/setup memakai `ExtensionProcess`; legacy tanpa subprocess dimuat direct dalam `_LegacyImportManager` yang mengisolasi import context dengan lock.
- `GeneratorRegistry.initialize()` membuat instance dan menyimpan generator, manifest, serta load errors. `reload()` menghentikan/unload instance, membersihkan import state, lalu menemukan ulang extension.
- `get_ready_generator()` mengecek download/weights dan load; registry memiliki lifecycle lock. Model dapat dialihkan dan di-unload untuk batas VRAM.
- README menetapkan `manifest.json` + `generator.py` sebagai ekstensi model; proses extension ditangani di jalur terpisah. Extension bisa punya banyak node, sources, shared weights dan variants.

**Interpretasi:** registry bukan sekadar daftar plugin: discovery, validasi kontrak, status error, weights, model identity, resource lifecycle, dan runtime adapter menjadi satu subsystem. Kompleksitas ini masuk akal untuk model Python/GPU, tidak perlu disalin untuk native Rust functions.

## 4. Workflow dan run records

- README menjelaskan graph editor dengan input → extension node → output scene dan koneksi. Agent endpoint `api/routers/agent.py` memiliki `_build_workflow_graph()` yang merangkai source, extension steps berurutan, output node, dan edges.
- `api/routers/workflow_runs.py` menyediakan persisted run history, children, update record workflow dari renderer, create run from image, status, cancel. Backend generation diserahkan sebagai background task.
- `api/main.py` startup menginisialisasi registry dan run history; shutdown menghentikan history, unload generators, dan unload local LLM.
- Workflow model scene punya batas deklarasi: input `scene` model-only dan satu input; README menyebut kontrak ini eksplisit.

**Batas:** source yang dibaca membuktikan workflow graph dan lifecycle API, bukan bahwa semua workflow merupakan DAG generik dengan arbitrary branching atau scheduler terdistribusi. README dan agent helpers mencontohkan jalur berurutan. Perlu audit terpisah UI executor untuk seluruh semantics graph.

## 5. Processing engine

- `api/services/mesh_ops/registry.py`: `MeshOpsRegistry` menolak ID invalid/duplikat, mendeskripsikan operasi, menyelesaikan default, memvalidasi/clamp parameter, lalu menjalankan fungsi operasi pada input mesh.
- `api/services/image_ops/registry.py`: pola serupa untuk image; juga menolak unknown params, validasi type/select/range, dan cek readiness sebelum eksekusi.
- `api/services/mesh_ops/` tree menunjukkan operasi terpisah untuk geometry, repair, transform, inspection, real-scale, processing, dan patch GLB. `api/services/image_ops/` memisahkan framing, outputs, requirements, builtin, remove background.
- `api/routers/agent.py` membangun function calling tools dari operasi mesh yang menandai `agent` metadata; `_run_agent_op()` dispatch melalui `/optimize/op/{id}`.
- README menyatakan mesh import dapat di-smooth/decimate dan hasil ditulis kembali ke workspace.

**Interpretasi:** generator inference dan deterministic processing adalah lapisan berbeda. Ini pola kuat untuk Aetheria: AI memilih operasi terkontrak; engine deterministik menjalankan dan memvalidasi hasil.

## 6. Application/API integration

`api/main.py` menginisialisasi FastAPI lifespan dan mendaftarkan router status/settings/model/generation/optimize/extensions/export/workflow-runs/agent/llm/image. API guard dikonfigurasi terpisah; workspace serving memakai direktori registry yang dapat berubah. `agent.py` menyatukan local llama.cpp atau OpenAI-compatible provider dan tool use, namun tool UI/client dijalankan oleh app bridge, dengan confirmation flag untuk operasi berisiko.

**Fakta penting:** Modly mengintegrasikan beberapa provider untuk agent/generation, tetapi bukan abstraksi universal untuk semua creative engines. Model-local inference merupakan produk utama.

## 7. Kelebihan, biaya, risiko

| Area | Kekuatan yang terbukti | Biaya/batas |
|---|---|---|
| Registry | Discovery manifest, multi-node, status error, lifecycle, weights | Banyak aturan khusus model/download/runtime; registry berpotensi gemuk |
| Runner | JSON protocol, progress/cancel, subprocess worker, typed artifact revalidation | Worker protocol lifecycle dan recovery menambah kompleksitas; bukan sandbox penuh |
| Processing | Registries per-domain dengan schemas, defaults, readiness, dispatch | Parameter policy tidak selalu identik antar registry; misalnya image menolak unknown keys, mesh implementation perlu ditinjau per detail |
| Workflow | Graph editor, run status/history/cancel, artifact handoff | Source terpilih tidak cukup membuktikan arbitrary DAG semantics |
| Agent tools | Function schema dibangun dari registry + app-side tool bridge | Surface agent-specific; confirmations dan budgets harus eksplisit |

## 8. Test/source evidence

Audit ini memeriksa implementasi source pada commit pinned, bukan menjalankan Modly. `api/services/mesh_ops/registry.py` dan `api/services/image_ops/registry.py` memuat registries/dispatchers; referensi ini membuktikan source behavior yang terlihat, bukan fixture coverage atau runtime correctness seluruh operasi. Sebelum implementasi port, jalankan test suite upstream untuk operasi yang dipilih dan buat parity fixtures clean-room di Aetheria; tidak ada Modly tests yang dijalankan untuk dokumen ini.

## 9. Rujukan source

Semua link memakai commit baseline `ac9baa5068332c125b2a9cd3fc565ece967ad337`:

- [README.md](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/README.md)
- [api/main.py](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/api/main.py)
- [api/runner.py](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/api/runner.py)
- [api/services/generator_registry.py](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/api/services/generator_registry.py)
- [api/services/extension_process.py](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/api/services/extension_process.py)
- [api/services/mesh_ops/registry.py](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/api/services/mesh_ops/registry.py)
- [api/services/image_ops/registry.py](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/api/services/image_ops/registry.py)
- [api/routers/agent.py](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/api/routers/agent.py)
- [api/routers/workflow_runs.py](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/api/routers/workflow_runs.py)
- [LICENSE](https://github.com/lightningpixel/modly/blob/ac9baa5068332c125b2a9cd3fc565ece967ad337/LICENSE) — MIT; adaptation plan does not copy code.
