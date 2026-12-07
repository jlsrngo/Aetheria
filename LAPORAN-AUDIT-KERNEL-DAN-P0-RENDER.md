# Laporan Audit Integrasi Kernel & Perbaikan Bug P0 Render/Material Aetheria

Tanggal: 2026-12-07  
Branch: `main` (dibangun di atas commit `fb7fbfd` & `1090d7d`)

---

## 1. Ringkasan Eksekutif & Pembagian Tanggung Jawab Kernel

Audit dan perbaikan menyeluruh dilakukan untuk memastikan seluruh subsystem Aetheria beroperasi sebagai satu engine terintegrasi dengan batas kepemilikan yang tegas tanpa membuat kernel duplikat:

- **Forma (`core/forma-core`, `core/forma-lang`):** Satu-satunya authoritative geometry kernel, kini juga memiliki sesi CPU murni transaksional `FormaSession` (`core/forma-lang/src/session.rs`) yang terdaftar dalam `scripts/forma-sync.mjs`. `FormaSceneSession` di `aetheria-render` mendelegasikan operasi sesi ke `forma_lang::session`.
- **Construction (`core/aetheria-engine/src/studio/universal_construction`):** `planner::plan_and_build_session` menyusun urutan dependensi DAG, mengeksekusi langsung di `FormaSession` tanpa pembangunan ganda `FlushWith`, mengisi `assembly_bounds` serta `rig_groups`, dan mengevaluasi `overall_bounds` + `reference_hints.bilateral_symmetry`.
- **Rig (`core/rig-core`, `core/rig-lang`, `core/aetheria-render/src/rig_core_bridge.rs`):** `RigSystem::evaluate(&self)` kini non-mutating melalui klon skeleton transien (`F1`), dilengkapi `apply_bone_poses` & `reset_pose`. `rig_core_bridge` mengonversi Z-up ke Y-up, mempertahankan face-corner UV & tangent, mengevaluasi `rig.evaluate()` 1× per frame (`F10`), dan mengekspor `TEXCOORD_0`, `TANGENT`, serta `materials` pada `export_arbitrary_rig_glb_bytes` (`F-26`).
- **Motion (`core/motion-core`, `core/motion-lang`):** `SimulationWorld::step_fixed()` mengevaluasi `KinematicChain` (FK & FABRIK IK, `F7`), `bake()` mereset `sim_time` & `step_index` agar re-bake deterministik, `sample_interpolated(t)` menginterpolasi snapshot, dan `snapshot_to_pose_map` meneruskan transform ke `RigSystem::apply_bone_poses`.
- **Material Core (`core/material-core`, `core/material-lang`):** Terhubung ke pipeline scene terpadu melalui `UnifiedScene::bake_materials` dan `compositional_kernel` (`SPEC_MATERIAL_GBNF` + `material_doc`). Masalah tanda slope Y normal di `pack.rs`, sRGB-linear, double-opacity, sidecar `outputPaths`, dan GLB PBR faktor P0 telah diselesaikan.
- **Unified Scene Orchestration (`core/aetheria-engine/src/studio/unified_scene.rs`):** Kontrak data dan orkestrasi non-kernel (`UnifiedScene`, `SceneEntity`, `EvaluatedSceneFrame`) yang menghubungkan `ConstructionIr -> FormaSession -> RigSystem -> SimulationWorld -> MaterialSystem -> RigRenderer / GLB`.

---

## 2. Matriks Integrasi Subsystem

| Jalur Integrasi | Status | Bukti Uji Terverifikasi |
|---|---|---|
| `ConstructionIr -> Planner -> FormaSession` | **FULLY INTEGRATED** | `universal_geometry_benchmarks` (`8/8`), `unified_kernel_e2e` (`2/2`) |
| `UnifiedScene (Construction -> Forma -> Rig -> Motion -> Material -> Render/GLB)` | **FULLY INTEGRATED** | `unified_kernel_e2e` (`2/2` dengan GPU `RigRenderer` & GLB) |
| `CompositionalKernel (Forma + Rig + Motion + Material Core -> MeshData)` | **FULLY INTEGRATED** | `compositional_kernel_e2e` (`4/4`) |
| `Motion (SimulationWorld + KinematicChain) -> Rig (apply_bone_poses) -> DQS` | **FULLY INTEGRATED** | `motion-core` (`21/21`), `rig-core` (`6/6`), `rig_core_bridge_test` (`1/1`) |
| `Material Core -> Forma UV -> Render / GLB PBR` | **FULLY INTEGRATED** | `material-core` (`27/27`), `material-lang` (`3/3`), `material_contract_tests` (`6/6`) |
| `FormaSceneSession` compatibility wrapper -> `forma_lang::session` | **PARTIALLY INTEGRATED** (wrapper tipis; `Cargo.toml` masih membekukan dep edge) | `forma-sync --check`, `forma-lang` (`92/92`) |
| Legacy 22-bone preset rigging di `aetheria-render` | **PARTIALLY INTEGRATED** (dipertahankan sebagai adapter kompatibilitas) | `aetheria-render --lib` (`129/129`), `m6_visual_regression` (`1/1`) |

---

## 3. Daftar Bug & Perbaikan yang Diselesaikan

### A. Cross-Kernel Integration & Arsitektur (`fb7fbfd`)
- **`F1`** (`core/rig-core/src/rig_scene.rs`): Menghilangkan akumulasi mutasi driver pada `RigSystem::evaluate(&self)` + menambah `apply_bone_poses` & `reset_pose`.
- **`F2` (session layer)** (`core/forma-lang/src/session.rs`, `core/aetheria-render/src/parametric/forma_bridge.rs`, `planner.rs`, `compositional_kernel.rs`): Mengekstrak `FormaSession` murni-CPU keluar dari crate renderer.
- **`F7`** (`core/motion-core/src/world.rs`): Mengevaluasi `KinematicChain` FK/FABRIK di `step_fixed()`, menambah `sample_interpolated`, `snapshot_to_pose_map`, serta reset waktu di `bake()`.
- **`F8`** (`planner.rs`, `character_preview.rs`): Mengisi `assembly_bounds` dan `rig_groups`, mengevaluasi `overall_bounds` & `reference_hints.bilateral_symmetry`, serta menyambungkan `forma_auto_rig_scene_with_groups`.
- **`F9`** (`compositional_kernel.rs`, `unified_scene.rs`): Menyatukan evaluasi 4 kernel termasuk `material_doc` & penggerak pose Motion ke Rig.
- **`F10`** (`rig_core_bridge.rs`): Evaluasi `rig.evaluate()` cukup 1× per frame, bukan per mesh.
- **`F11` (Planner)** (`planner.rs`): Menghapus pembangunan ganda komponen `FlushWith`.
- **`F12` (`rig_core_bridge.rs`) & `F-26`**: Memperbaiki konversi Z-up ke Y-up, split corner UV, tangent real, dan glTF `materials` pada `export_arbitrary_rig_glb_bytes`.

### B. P0 Rendering, Material, Stage & Sidecar (`fb7fbfd` & `1090d7d`)
- **`F-01` & `F-02`**: `@builtin(front_facing)` normal reversal untuk permukaan `doubleSided` di `toon.wgsl` & `toon_gbuffer.wgsl`, plus `shadow_depth_nocull_pipeline` di `renderer.rs` & `gbuffer_pass.rs`.
- **`F-03` & `F-05`** (`character_preview.rs`): Menghilangkan opacity ganda (`opacity²`) saat `albedo_png` sudah membawa alpha, dan menjaga `alpha_blend` untuk part Forma untextured ber-alpha `< 0.99`.
- **`F-04` & `F-06`** (`shadow_depth.wgsl`, `toon.wgsl`, `toon_gbuffer.wgsl`): Fragment `discard` pada shadow pass untuk material `MASK`, `discard` untextured `MASK`, dan clamping alpha `1.0` pada draw untextured `OPAQUE`.
- **`F-07`** (`gbuffer_pass.rs`): `alpha_pipeline` (`FacePatch`) di NprV3 memakai `ColorWrites::empty()` pada MRT1–3 serta depth bias `(-2, -1.0)` agar tidak menghasilkan halo outline palsu.
- **`F-10`** (`rig_studio.rs`): `forma_resolve_material_system` mendukung `outputPaths` dan validasi `contains_path`.
- **`F-11` & `F-25`** (`forma_texture_painter.rs`): Sinkronisasi kombinasi AO (`min`) ke `maps.orm` & `maps.ao_map`, serta konversi sRGB ke linear pada fallback `base_color`.
- **`F-12` (`pack.rs`)**: Mengubah `ny = -gy * scale` pada `height_to_normal_rgba` agar konsisten dengan konvensi OpenGL `+v = +B` di `bake.rs`.
- **`F-13`** (`stage.rs`): Transformasi tangent stage GLB prop memakai matriks `linear` orthogonalized terhadap normal + handedness, serta mempertahankan seluruh primitive & tekstur PBR (`baseColor`, `normal`, `orm`, `emissive`).
- **`F-19`, `F-20`, `F-22`, & `F-23`**: Mempertahankan scalar PBR factor pada MToon (`F-19`), mencegah material glTF AO-only tanpa `metallicFactor` eksplisit menjadi metallic `1.0` (`F-20`), menyelaraskan export linear `baseColorFactor` di `rigged_glb.rs` + konversi linear-ke-sRGB di `gltf_model.rs` (`F-22`), serta menerapkan uniform `emissiveFactor` pada draw bertekstur maupun untextured (`F-23`).

---

## 4. Hasil Pengujian Terverifikasi

### Commit `1090d7d` (Pasca perbaikan P0 terakhir)
- `cargo test -j 1 -p material-core` → **27 passed, 0 failed** (`7` lib termasuk `height_to_normal_opengl_y_matches_bake_convention`, `1` `anchored_visage_tests`, `4` `bake_gates_tests`, `5` `batch2_foundation_tests`, `4` `ir_and_presets_tests`, `6` `texturecraft_integration_tests`).
- `cargo test -j 1 -p aetheria-render --lib --test material_contract_tests --test rig_core_bridge_test --test m6_visual_regression` → **137 passed, 0 failed** (`129` lib termasuk validasi Naga WGSL, `6` `material_contract_tests` termasuk `p0_shader_stage_and_pbr_contract_fixes_hold`, `1` `rig_core_bridge_test`, `1` `m6_visual_regression`).
- `cargo test -j 1 -p aetheria-engine --test unified_kernel_e2e --test compositional_kernel_e2e --test universal_geometry_benchmarks` → **14 passed, 0 failed** (`2` GPU E2E `unified_kernel_e2e` karakter & mekanis, `4` `compositional_kernel_e2e`, `8` `universal_geometry_benchmarks`).
- `cargo test -j 1 -p aetheria-engine --lib` → **413 passed, 0 failed**.
- `cargo test -j 1 -p aetheria-desktop` → **5 passed, 0 failed**.

### Suite Terverifikasi pada Commit `fb7fbfd` (tidak dimodifikasi ulang di `1090d7d`)
- `node scripts/forma-sync.mjs --pin 48d3a9879a6b3662c47b7647edee0e91d1ef3d6c --src .cache/forma-upstream --check` → **OK** (`pin=48d3a98 crates=4 files=95 patched=16 overlays=30`).
- `cargo check --workspace --tests -j 1` → **PASS** (`0` errors, `0` warnings).
- `cargo test -j 1 -p forma-lang` → **92 passed, 0 failed**.
- `cargo test -j 1 -p rig-core` → **6 passed, 0 failed**.
- `cargo test -j 1 -p rig-lang` → **6 passed, 0 failed**.
- `cargo test -j 1 -p motion-core` → **21 passed, 0 failed**.
- `cargo test -j 1 -p motion-lang` → **14 passed, 0 failed**.
- `cargo test -j 1 -p material-lang` → **3 passed, 0 failed**.

### Dinyatakan `NOT RUN`
- Full `npm run test:fast` (`Vitest` / `Vite` / `Playwright` UI E2E; tidak ada kode UI/frontend yang diubah).
- Test binary standalone `forma-core`, `forma-print`, dan `forma-wasm` (hanya diverifikasi lewat kompilasi/dependen `forma-lang`).
- Packaging `--release` (`bundle:prepare` / `tauri:build`, dilarang oleh `AGENTS.md` §2.3 untuk dev/E2E).

---

## 5. Sisa Temuan Terbuka (Non-P0 & Utang Arsitektur)

Item berikut masih terbuka dan terdokumentasi di `docs/AETHERIA-CURRENT-STATE-AUDIT.md` dan `docs/AETHERIA-POST-SYNC-STATUS.md`:

### A. Rendering & Material P1/P2
- **`F-08` (`surfaceMode` heuristics):** Opsi eksplisit `"standard"` masih dapat tertimpa oleh heuristik nama part.
- **`F-09` (`face_sdf` vs LSCM head):** `face_sdf` menimpa `mtoon_params.xy` dan berasumsi UV planar `[0..1]`, belum kompatibel penuh dengan kepala LSCM unwrap.
- **`F-14` (Transparent sorting):** Item `alpha_blend` Toon/MToon belum disortir back-to-front terhadap kamera.
- **`F-15` (Paritas NprV3):** `toon_gbuffer.wgsl` / `gbuffer_pass.rs` belum memiliki `rim_color`/`rim_lift` custom MToon, `forehead_lift`, warm SSS terminator, painterly finish, dan alpha blend `CutoutPart`/`Backdrop25d`.
- **`F-16` & `F-17` (Parallax & Sampler):** `height_scale` ter-hardcode `0.015` dengan sampling mip-0, serta sampler memakai `ClampToEdge` dan `anisotropy_clamp = 1` pada `data_sampler`.
- **`F-24` (Binding granularity):** `material-lang` membake 1 material per part, belum per face (`Tag`/`MatId`).
- **`F-27` (Preset & dead helper):** `presets/anisotropic_fiber.json` belum mendefinisikan `toon.surfaceMode`; helper `paint_procedural_part_texture_png` di `character_preview.rs` masih tersisa tanpa caller.
- **`F-28` (`squash_stretch` & fallback tangent):** Deformasi `squash_stretch` memakai `mat3(model)` (bukan matriks normal cofactor) dan fallback tangent `[1,0,0,1]` kolinear terhadap `±X`.

### B. Performa & Pembersihan `Cargo.toml` / Crate Boundary
- **`F-18` & `F-21`:** `enrich_baked_maps_with_mesh_maps` meraytrace 4 map bantu (`thickness`, `bent_normal`, `position`, `id`) yang belum diteruskan ke export GLB.
- **`F2`–`F6` (Dibiarkan karena `Cargo.toml` frozen per `AGENTS.md` §2.3):** Dependency `forma-print` & `motion-lang` di `core/aetheria-render/Cargo.toml`, crate vendor tanpa caller runtime (`hullyeah-core`, `jolteon-ir`, `jolteon-cpu`, `jolteon-bvh`, `bonedry-lint`), serta modul rig 22-tulang/2.5D kompatibilitas di `aetheria-render`.
- **Catatan kompilasi Windows:** `cargo check --workspace --tests` tanpa batas paralelisme dapat memicu OOM pada `rustc`; gunakan flag `-j 1`.

---

## 6. Dokumen Kanonik Terkait
- `docs/ARCHITECTURE.md`
- `docs/CONSTRUCTION.md`
- `docs/RIG.md`
- `docs/MOTION.md`
- `docs/MATERIAL.md`
- `docs/AETHERIA-CURRENT-STATE-AUDIT.md`
- `docs/AETHERIA-POST-SYNC-STATUS.md`
