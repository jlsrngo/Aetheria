# Aetheria — LLM 3D Artist Intelligence: Audit & Mapping

## 1. Audit Implementasi Eksisting

| Subsistem | Lokasi Terverifikasi | Status | Apa yang Diperluas / Tidak Diduplikasi |
|---|---|---|---|
| LLM Providers & Model Routing | `core/aetheria-engine/src/provider/`, `session/model.rs` | **Sudah ada** | Dipakai ulang apa adanya; tidak membuat router/pool baru |
| System Prompt & Dynamic Context | `session/agent_turn/context.rs`, `dynamic_context.rs` | **Sudah ada** | Diperluas dengan injeksi role `3D_ARTIST_INTELLIGENCE` + retrieval pengetahuan domain 3D terikat cap (`DynamicContextCaps`) |
| Vision & Preview | `session/agent_turn/vision.rs`, `vision_caption.rs`, `tool/rig_studio.rs` (`preview`) | **Sudah ada** | Dipakai ulang untuk inspeksi preview & loop perbaikan terarah |
| Tool Registration & `rig_studio` | `tool/mod.rs`, `tool/capability.rs`, `tool/rig_studio.rs` | **Sudah ada** | Diperluas pada `rig_studio` (`describe` topik `geometry_ops` / `artist_3d` + aksi `artist_plan` / `artist_repair`) |
| Parametric Geometry & Domains | `core/aetheria-rig/src/parametric/{geometry_core,generator,grammar,domains,scene_desc,style_desc,qa_loop,cache}.rs` | **Sudah ada** | Dipakai sebagai eksekutor deterministik tanpa duplikasi |
| Universal Scene Description | `core/aetheria-rig/src/schema.rs` (`PropSpec.generator`), `stage.rs` | **Sudah ada** | Diperluas lewat kompilasi `Artist3dPlan` → `PropSpec.generator` / `RigFilmSpec` |

## 2. Rencana Implementasi Inkremental (`core/aetheria-engine/src/studio/artist_3d.rs` + `rig_studio.rs` + `dynamic_context.rs`)

1. **Role & Dynamic Knowledge (`artist_3d_knowledge.rs` <= 250 baris):**
   - Role `3D_ARTIST_INTELLIGENCE` (Design Interpretation → Anatomy → Construction Strategy → Planning → Evaluation).
   - Modul pengetahuan domain komposabel (`architecture`, `vehicles`, `furniture`, `characters`, `mechanical`) yang bisa digabung (mis. kursi mekanis = `furniture + mechanical`) dan disaring sesuai relevansi prompt di bawah cap token.
2. **Capability Discovery & Complexity/Resource Budget (`artist_3d.rs` <= 420 baris):**
   - `discover_geometry_capabilities(task_hint)`: mengekspos operasi nyata di `aetheria_rig::parametric` (`prim_box`, `prim_sphere`, `prim_cylinder`, `prim_cone`, `prim_torus`, `prim_capsule`, `prim_plane`, `extrude_profile`, `revolve_profile`, `sweep_along_path`, `loft_profiles`, `subdivide_midpoint`, `repeat_grid`, `mirror`, `along_path`, `facade_division`, `snap_to_floor`), input/output, batasan (`65_536` verts/tris, `MAX_RECURSION_DEPTH=8`), serta menolak operasi yang tidak didukung (mis. `boolean_csg`, `sculpt_brush`) dengan `[PERIKSA]` dan alternatif nyata.
   - `TaskComplexity` (`Simple`, `Medium`, `Complex`) + `ArtistResourceBudget` (`max_plan_iters`, `max_repair_iters`, `max_tool_calls`, `max_vertices`, `max_tris`).
3. **Structured Contract, Targeted Repair & Preview Integration (`artist_3d.rs` + `rig_studio.rs`):**
   - `Artist3dConstructionPlan` (`intent`, `design`, `components[]`, `relationships[]`, `style`, `complexity`) dikompilasi deterministik menjadi `ParametricGeneratorSpec` (`Composite` + sub-komponen), dieksekusi dengan `evaluate_generator` + `lint_parametric_mesh`, dirender preview PNG via `RigScene`, dan mendukung `patch_component(plan, component_id, patch)` (hanya membangun ulang komponen terdampak tanpa mengulang seluruh objek!).
4. **Tests & Benchmark (`core/aetheria-engine/tests/artist_3d_integration.rs`):**
   - 10 skenario uji end-to-end (meja sederhana, kursi detail, gedung bertingkat, motor futuristik, rakitan mekanis, karakter berbusana/rambut, objek deskripsi bebas, rekonstruksi dari deskripsi gambar, modifikasi 1 komponen, pemulihan dari plan invalid) + metrik kuantitatif (valid plan rate, completion rate, geometry QA rate, cache hit, latensi).
