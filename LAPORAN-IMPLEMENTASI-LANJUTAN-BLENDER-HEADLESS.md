# Implementasi Lanjutan Aetheria Menuju Setara Blender (Mode Headless & LLM-Driven)

**Tanggal:** 10 Desember 2026  
**Baseline Repo:** `b8755d9` (11-unit `core/` arsitektur terpadu)  
**Referensi Pembanding:** [`https://github.com/blender/blender`](https://github.com/blender/blender) (`source/blender/*` & `intern/*`)  
**Prinsip Wajib:** Headless / LLM-driven dengan UI minimalis ([`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), [`AGENTS.md`](AGENTS.md)) — semua peningkatan kemampuan ditaruh di **owner crate** masing-masing, dikendalikan via kontrak IR/tool (`Construction IR`, `Forma-Pipe`, `Rig-Pipe`, `Universal Motion IR`, `Material IR`), tanpa membangun UI editor raksasa ala desktop Blender dan tanpa membuat solver tandingan.

---

## 1. Inventaris Lengkap Repositori `blender/blender` vs Kondisi Aetheria (`b8755d9`)

Berdasarkan inspeksi langsung struktur `https://github.com/blender/blender`:
- **Root:** `.gitea`, `.github`, `.well-known`, `assets`, `build_files`, `doc`, `extern`, `intern`, `lib`, `locale`, `release`, `scripts`, `source`, `tests`, `tools`
- **`source/blender/` (33 modul):** `animrig`, `asset_system`, `blendthumb`, `blenfont`, `blenkernel`, `blenlib`, `blenloader`, `blenloader_core`, `blentranslation`, `bmesh`, `compositor`, `cpucheck`, `datatoc`, `depsgraph`, `draw`, `editors`, `freestyle`, `functions`, `geometry`, `gpu`, `ikplugin`, `imbuf`, `io`, `makesdna`, `makesrna`, `modifiers`, `nodes`, `python`, `render`, `sequencer`, `shader_fx`, `simulation`, `windowmanager`
- **`intern/` (28 library internal):** `clog`, `cycles`, `dbus_dynload`, `draco_bridge`, `dualcon`, `eigen`, `ghost`, `guardedalloc`, `iksolver`, `itasc`, `ktx_bridge`, `libc_compat`, `libmv`, `mantaflow`, `memutil`, `meshoptimizer_bridge`, `mikktspace`, `opensubdiv`, `openvdb`, `profile`, `quadriflow`, `renderdoc_dynload`, `rigidbody`, `sky`, `slim`, `uriconvert`, `utfconv`, `wayland_dynload`

### A. Pemetaan `source/blender/*` ke Aetheria

| Modul `source/blender/` | Pemilik di Aetheria | Status (`b8755d9`) | Catatan untuk Mode Headless LLM |
|---|---|---|---|
| `blenkernel`, `depsgraph`, `blenloader*`, `makesdna`, `makesrna` | `core/scene-core` (`unified_scene.rs`, `depsgraph.rs`, `datablocks.rs`, `scene_registry.rs`, `construction/`) | **ADA** | Sudah memakai Serde IR, `SceneDepsgraph`, dan `DatablockStore` persisten. |
| `bmesh`, `geometry`, `modifiers` | `core/geometry` (`src/core/*`, `src/lang/*`, `src/modifiers/`) + `core/conditioning` | **PARSIAL** | Core BMesh/Boolean/Subsurf/Loft/Sweep/SDF + `ModifierStack` ada; kurang *garment panels*, brush `ClayStrips`/`Symmetrize`, & graph re-edit langsung di `lang/`. |
| `freestyle` | `core/render-gpu` (`outline.wgsl`, `gbuffer_outline.wgsl`) + `core/geometry/src/stroke_fx/` | **ADA** | 5-tier G-Buffer outline + OKLab Medoid SSAA + geometric anime stroke FX aktif. |
| `animrig`, `ikplugin` | `core/rigging` (`src/core/*`, `src/bonedry_*`, `src/shapekeys/`) + `core/motion` | **PARSIAL** | FABRIK, AimAt, CopyRot, GVB/CoR, twist bone, `ShapeKeyBank` (RMS) ada; kurang **IK/FK Snap, Space Switching, CopyTransforms, Limit*, ARKit/FACS, Lip-sync Fonem, Retargeting aktif**. |
| `simulation` | `core/motion` (`jolt_physics.rs`, `xpbd_softbody.rs`, `particles.rs`, `secondary_physics.rs`) | **PARSIAL** | Jolt rigid/ragdoll/character + XPBD cloth ada; kurang **cloth self-collision, hair dynamics terintegrasi, GPU particle rendering, & fluid/smoke opsional**. |
| `draw`, `gpu`, `render` | `core/render-gpu` (`wgpu`) + `core/render-cpu` | **PARSIAL** | GPU baru punya **1 directional light** + 1 shadow map (`2048x2048`) + cel/MToon; kurang **Point/Spot/Area lights, CSM, DoF GPU, SSAO/SSGI, IBL probes, GPU tonemap**. |
| `nodes`, `functions`, `shader_fx` | `core/material` (`ir.rs`, `procedural.rs`, `bake.rs`, `paint.rs`) + `core/motion/src/visual_effects.rs` | **ADA (IR)** | Cukup di level IR & baked maps; editor graf node GUI sengaja **tidak dibangun**. |
| `compositor` | `core/scene-core/src/compositor/` + `core/render-cpu/src/cpu/postfx.rs` | **PARSIAL** | Baru CPU `Bloom`, `ColorGrade`, `Vignette`; belum ada **AOV multi-pass** (`Depth`, `ObjectID`, `Shadow`, `Emission`). |
| `sequencer` | `core/scene-core/src/sequencer/` + `video_export.rs` + `core/audio/` | **PARSIAL** | Shot Cut/CrossDissolve & FFmpeg MP4/AAC ada; kurang animasi *focal length*, *rack focus*, *motion blur* per-objek, & *phoneme alignment*. |
| `asset_system` | `core/scene-core/src/scene_registry.rs` | **BELUM PENUH** | Baru registrasi scene aktif; belum ada **Asset Prefab / Pose / Material Library** untuk reuse lintas episode. |
| `imbuf` | `core/conditioning/src/png.rs` + `core/render-cpu/src/cpu/{encode,jpeg,loaders}.rs` | **ADA** | Encode/decode PNG/JPEG/EXR tersedia. |
| `io` | `core/geometry/src/core/{export,import,step_brep}.rs` + `core/conditioning/src/io.rs` | **ADA (Terpilih)** | glTF/GLB (`EXT_mesh_gpu_instancing`), OBJ, STL, USDA/USDZ, STEP, 3MF ada. `.fbx` / `.abc` sengaja **di-skip**. |
| `python` | `core/llm-runtime` (`session/`, `tool/`, `mcp/`) | **DIGANTI LLM** | Di Aetheria kontrak kontrolnya adalah Agent tools + JSON/DSL, bukan scripting Python `bpy`. |
| `editors`, `windowmanager`, `blenfont`, `blentranslation`, `blendthumb`, `cpucheck`, `datatoc`, `blenlib` | `apps/` (minimal UI) + `core/studio-host` + Rust std/crates | **DI-SKIP (Minimal UI)** | UI Editor berat Blender tidak dibutuhkan pada arsitektur Headless LLM. |

### B. Pemetaan `intern/*` ke Aetheria

| Library `intern/` Blender | Status di Aetheria | Catatan |
|---|---|---|
| `cycles` | `core/render-cpu` (`path_cycles.rs`, `bsdf.rs`, `fast_eevee.rs`) | OpenPBR + `transmission` ada; kurang **Subsurface Scattering (SSS), Hair BSDF, Denoiser penuh**. |
| `openvdb`, `dualcon`, `quadriflow`, `slim`, `mikktspace` | `core/conditioning` (`voxel.rs` Surface Nets, `quad.rs` 4-RoSy, `uv.rs`) + `core/geometry/src/core/tangents.rs` | Sudah diimplementasikan pure-Rust tanpa dependency C++ berat. |
| `opensubdiv` | `core/geometry/src/core/ops.rs` (`subsurf_catmull_clark_creased`) + `core/conditioning/src/subdiv.rs` | Sudah ada. |
| `iksolver`, `itasc` | `core/rigging/src/bonedry_solve/{fabrik,ik_2bone,ik_sdls}.rs` | Sudah ada; perlu dilengkapi constraint high-level (`constraints.rs`). |
| `rigidbody` | `core/motion/src/jolt_physics.rs` | Sudah ada via JoltPhysics. |
| `sky` | `core/render-cpu/src/cpu/env.rs` (CPU) | Belum ada **physical sky / IBL dinamis di `core/render-gpu`**. |
| `mantaflow` | **BELUM ADA** | Simulasi grid/voxel asap, api, & fluida (opsional Wave 4). |
| `meshoptimizer_bridge`, `draco_bridge`, `ktx_bridge` | `core/conditioning` (`remesh.rs`, `bake.rs`) | QEM decimation & texture compression/baking sudah ditangani di `conditioning`/`material`. |
| `libmv`, `ghost`, `wayland_dynload`, `dbus_dynload`, `renderdoc_dynload`, `eigen`, `guardedalloc`, `memutil`, `clog`, `libc_compat`, `profile`, `uriconvert`, `utfconv` | Diganti Tauri/`tao`/`wry` (`studio-host`), `glam`/`nalgebra`, & Rust std | Tidak perlu replikasi modul C/C++ Blender-spesifik ini (termasuk `libmv` matchmoving kamera live-action). |

---

## 2. Rencana Implementasi Lanjutan (4 Wave Berurutan — Tanpa UI Berat)

Semua wave di bawah berfokus murni pada **kapabilitas engine & kontrak LLM/IR**, sehingga Agen AI dapat menyutradarai animasi 3D penuh secara headless lalu me-render video MP4/AAC atau frame offline berkualitas produksi.

---

### Wave 1 — Karakter Ekspresif, Kontrol Animator & Sinkronisasi Audio (`core/rigging`, `core/audio`, `core/scene-core`)

**Tujuan:** Membuat karakter dapat berinteraksi dengan properti, bergerak alami tanpa patah, dan berbicara/berekspresi akurat sesuai audio dialog.

1. **Constraint Animator Lengkap (`core/rigging/src/core/constraints.rs`):**
   - Tambah varian pada `RigConstraint` + evaluasi deterministik:
     - `CopyTransforms` (pos + rot + scale blending).
     - `LimitRotation` & `LimitLocation` (clamping sudut sendi anatomis agar pose LLM tidak patah/terpelintir).
     - **Parent Space Switching** (`SpaceAnchor`: mengikat tulang mis. `hand_r` ke `prop_sword` atau `world` lalu berpindah frame tanpa loncatan posisi).
     - Helper **IK/FK Seamless Snap** (`compute_ik_to_fk` & `compute_fk_to_ik` di `RigSystem`) yang bisa dipanggil lewat `rig_studio` / `Universal Motion IR`.
2. **ARKit/FACS Expressions & Viseme Fonem (`core/rigging/src/shapekeys/mod.rs` ↔ `core/audio/`):**
   - Standarkan preset target facial di `ShapeKeyBank` (minimal: `blink_l`, `blink_r`, `brow_up`, `brow_down`, `jaw_open`, `smile`, `frown`, serta viseme `A`, `E`, `I`, `O`, `U`, `M`, `F`).
   - Perluas `core/audio/voicebox_engine.py` + `UnifiedScene` agar output TTS mengekspor timeline fonem/viseme selain kurva RMS, sehingga mulut karakter bergerak sesuai huruf vokal/konsonan secara otomatis.
3. **Runtime Mocap Retargeting & Auto-Tuning Skin (`core/rigging` + `UnifiedScene`):**
   - Ekspos fungsi `retarget_clip_to_skeleton` di `RigSystem` (memanfaatkan aturan pemetaan tulang dari `bonedry_core` secara umum / non-humanoid) agar klip gerak bisa dipakai ulang lintas karakter beda tinggi/proporsi.
   - Tambahkan pass opsional *skinning auto-heal* berbasis `skin_metrics.rs`: uji 4 pose uji otomatis saat binding dan perhalus area *volume collapse* / *bleed* bila melewati ambang batas.

**Verifikasi Wave 1:**
- `cargo test -p rigging --lib` (unit test `SpaceSwitch`, `LimitRotation`, `IK/FK snap`, `viseme_A_E_I_O_U`, `retarget`).
- `cargo test -p scene-core` + E2E karakter memegang properti, melepasnya, dan berbicara dengan viseme sinkron audio.

---

### Wave 2 — Pencahayaan Multi-Light, Kamera Sinematik & Render Produksi (`core/render-gpu`, `core/render-cpu`, `core/scene-core`)

**Tujuan:** Mengangkat kualitas visual setara film anime/stylized dan lookdev Blender (lampu interior, spotlight drama, DoF, AOV compositing, dan parity offline raytracing).

1. **Multi-Light GPU & Cascaded Shadow Maps (`core/render-gpu`):**
   - Perluas uniform & shader (`renderer.rs`, `gbuffer_pass.rs`, `toon.wgsl`, `toon_gbuffer.wgsl`) dari 1 `light_dir` menjadi:
     - 1 Sun/Directional light dengan **CSM (Cascaded Shadow Maps, min. 2–3 cascade)** untuk adegan outdoor jarak jauh + karakter close-up tetap tajam.
     - Array **Point Lights & Spot Lights** (mis. hingga 16–32 lampu dinamis + attenuation, cone angle, & shadow atlas/slot) agar adegan malam, ruangan, api, atau panggung punya pencahayaan nyata.
2. **Efek Kamera & GI Real-Time di GPU (`core/render-gpu`):**
   - Tambah **IBL / Environment Sky** + **Screen-Space Ambient Occlusion (SSAO)** ringan yang menghormati style cel-shading anime (tidak mengotori kulit wajah dengan artefak SDF).
   - Tambah post-pass langsung di GPU: **Depth of Field (DoF)** berbasis Z-depth (`aperture`, `focus_distance`), **GPU Bloom**, dan **AgX / ACES Filmic Tonemapping** dengan parity terhadap `render-cpu`.
3. **Render Pass AOV & Kamera Sinematik (`core/scene-core/src/{compositor,sequencer,video_export}`):**
   - Ekspos AOV terstruktur (`Color`, `Depth`, `ObjectIdMask`, `Shadow`, `Emission`) ke `CompositorStack` sehingga efek seperti *depth fog*, *selective rim glow pada karakter tertentu*, dan *lens blur* bisa dikontrol dari IR.
   - Tambah dukungan *animated `fov` / focal length*, *rack focus target entity*, dan *per-frame camera shake/dolly easing* pada `ShotSequencer`.
4. **Offline Path-Tracing Parity (`core/render-cpu`):**
   - Lengkapi `core/render-cpu/src/cpu/bsdf.rs` & `path_cycles.rs` dengan **Subsurface Scattering (SSS)** nyata (kulit, daun, kain tipis), **Hair BSDF**, serta **Denoiser** (bilateral/albedo+normal guided) untuk render still frame / shot akhir beresolusi tinggi.

**Verifikasi Wave 2:**
- `cargo test -p render-gpu --lib` & `cargo test -p render-cpu --lib` (uji deterministik Multi-Light, CSM, DoF, SSS, & Denoiser).
- `node scripts/run-visual-regression.mjs` dengan skenario adegan malam/multi-light + DoF.

---

### Wave 3 — Dunia Luas, Aksi Kolektif, Kain Anti-Tembus & Partikel FX (`core/motion`, `core/geometry`, `core/scene-core`)

**Tujuan:** Mendukung adegan cerita penuh (banyak karakter berinteraksi, lingkungan kaya objek, efek partikel real-time, dan kain/rambut berlapis tanpa tembus).

1. **Cloth Self-Collision & Strand/Hair Collision (`core/motion/src/xpbd_softbody.rs` & `core/rigging`):**
   - Aktifkan spatial-hash *self-collision* cepat di XPBD cloth agar jubah, rok berlipat, dan selendang tidak saling menembus saat lari/bertarung.
   - Hubungkan constraint strand/hair (`bonedry_solve/groom3d.rs` / `xpbd_softbody`) ke kapsul/SDF badan & bahu pada `UnifiedScene`.
2. **Particle System Terintegrasi Render (`core/motion/src/particles.rs` → `core/render-gpu` & `video_export.rs`):**
   - Salurkan output simulasi `particles.rs` (posisi, rotasi, skala, warna, umur) menjadi batch instance (`DrawItem` / quad/mesh instance) di `UnifiedScene` → `render-gpu` untuk debu langkah kaki, percikan pedang, salju, daun gugur, dan sihir.
3. **NLA Clips, Root-Motion & Multi-Character Choreography (`core/motion` + `core/scene-core`):**
   - Tambah komposisi klip NLA (*repeating walk/idle cycles + additive gesture layers + crossfade*) di level `Universal Motion IR` dan `coordinator.rs`.
   - Dukungan *multi-actor interaction & avoidance* (karakter A berjabat tangan / bertukar properti dengan karakter B pada koordinat sinkron + menghindari tabrakan kapsul).
4. **Procedural World Scatter & Terrain Placement (`core/geometry` + `core/scene-core`):**
   - Tambah operator scatter deterministik (Poisson disk / density-weight di atas permukaan terrain mesh) yang langsung menghasilkan instancing node (`EXT_mesh_gpu_instancing`) di `UnifiedScene` & GLB export tanpa meledakkan ukuran JSON IR LLM.

**Verifikasi Wave 3:**
- `cargo test -p motion --lib` & E2E adegan 2 karakter + kain + partikel + environment instanced mengekspor MP4+AAC tanpa penetrasi parah.

---

### Wave 4 — Modeling Lanjutan, Material Animatif, Volumetric Opsional & Asset Library (`core/geometry`, `core/material`, `core/scene-core`, `core/llm-runtime`)

**Tujuan:** Melengkapi alat pembuatan aset dan komposisi episodik oleh LLM agar aset berkualitas tinggi dan dapat dipakai ulang antar-episode.

1. **Modeling Pakaian & Sculpting Lanjutan (`core/geometry`):**
   - Tambah generator *garment patterns* (panel kain, *seam/hem* keliman, lipatan terarah) di `core/geometry/src/core/{primitives,surfaces}.rs`.
   - Tambah `SculptMode::ClayStrips` dan operasi *topology symmetrize* di `core/geometry/src/core/deform.rs`.
   - Hubungkan graf parameter non-destruktif antara `core/geometry/src/lang/{pipeline,session}.rs` dan `geometry::modifiers::ModifierStack` sehingga LLM dapat melakukan revisi lokal pada langkah skrip tanpa membongkar ulang seluruh objek.
2. **Keyframe Parameter Material & Volumetric Opsional (`core/material`, `core/motion`, `core/render-gpu`):**
   - Izinkan `Universal Motion IR` menggerakkan uniform/parameter `Material` per-frame (misal: intensitas emissive, *alpha/dissolve cutoff*, pergeseran UV air/api).
   - *(Opsional bila cerita butuh asap/api 3D tebal)*: Tambah grid simulasi voxel ringan (low-res 3D density/temperature advection) yang di-raymarch sebagai volume pass di `render-cpu`/`render-gpu`.
3. **Headless Asset & Prefab Catalog (`core/scene-core` + `core/llm-runtime`):**
   - Bangun katalog prefab terisolasi per-workspace (karakter rigged, prop, pose library, material preset, NLA clip) yang dapat dipanggil ulang oleh LLM (`asset_ref`) dengan tetap menjaga kontrak isolasi `contains_path` & tanpa bundle statis `workspace/`.

**Verifikasi Wave 4:**
- `cargo test -p geometry --lib`, `cargo test -p material --lib`, `cargo test --workspace` + E2E full mini-episode (load reusable character prefab + garment + animasi multi-shot + efek material + export MP4/AAC).

---

## 3. Ringkasan Prioritas Eksekusi

| Urutan | Fokus | Dampak ke Kualitas Animasi Final |
|---|---|---|
| **1 (Wajib Terdekat)** | **Wave 1** (`IK/FK snap`, `Space Switch`, `Limit*`, `ARKit/Viseme` sinkron audio) + **Wave 2.1–2.2** (`Multi-Light GPU`, `CSM`, `DoF`, `GPU Tonemap`) | Langsung menaikkan ekspresi wajah, akting pegang objek, dan kualitas visual shot malam/indoor/sinematik secara drastis. |
| **2 (Produksi Adegan Penuh)** | **Wave 3** (`Cloth self-collision`, `Particle -> GPU`, `NLA multi-actor`, `Terrain scatter`) + **Wave 2.3** (`AOV` + `ShotSequencer`) | Memungkinkan adegan aksi kompleks, multi-karakter, dan lingkungan luas secara otomatis dari IR LLM. |
| **3 (Skalabilitas & Polish)** | **Wave 4** (`Garment`, `Animasi Material`, `Prefab Catalog`, `Volumetric` opsional) + **Wave 2.4** (`SSS/Hair/Denoiser` CPU) | Mempercepat produksi berseri antar-episode dan menyempurnakan render still/offline. |

---

## 4. Status Implementasi & Verifikasi Crate-by-Crate (Rust Idiomatik)

Seluruh Wave 1–4 telah diimplementasikan langsung di crate pemiliknya (single-authority, zero UI bloat):
- **`core/render-cpu`:** Spectral random-walk SSS (`trace_sss_random_walk` + NEE exit), `LOBE_HAIR` (`eval_hair_bsdf` / `eval_hair_pdf` / `OpenPbrParams::hair`), albedo/roughness edge-stopping di `denoise_atrous`. Verified: `cargo test -p render-cpu --lib` (**19 passed, 0 failed**).
- **`core/material`:** `CoordSpace::Triplanar`, noise `Multifractal`/`HeteroTerrain`/`Wave`/`Gabor`/`Brick`, `MeshMapKind::{SdfShadow, MatCap}`, `udim_tile_for_uv` / `udim_local_uv`. Verified: `cargo test -p material` (**30 passed, 0 failed**).
- **`core/rigging` & `core/audio`:** `RigConstraint::{CopyTransforms, LimitRotation, LimitLocation, ChildOf}`, 4-stage constraint solver, `snap_fk_to_ik` / `snap_ik_target_from_fk`, `ARKIT_STANDARD_KEYS` & `VISEME_PHONEME_KEYS`, `apply_viseme_weights`, `retarget_pose_from`, `auto_tune_skin_gate` + `SkinBinding::smooth_weights`, `words_to_viseme_timeline` (`voicebox_engine.py`). Verified: `cargo test -p rigging --lib` (**19 passed, 0 failed**).
- **`core/geometry` & `core/conditioning`:** `SculptMode::{ClayStrips, Layer, ClothFold, MultiplaneScrape}`, `symmetrize_mesh`, `screw_profile`, `make_garment_panel`, `ModifierKind::{Array, Lattice, Curve, Symmetrize}`, `QuadValenceStats` / `count_quad_valence_stats`. Verified: `cargo test -p geometry --lib` (**133 passed**) & `cargo test -p conditioning --lib` (**40 passed**).
- **`core/render-gpu`:** `NprV3Settings` multi-light Point+Spot (`GpuExtraLight`, hingga 8 lampu dinamis di `toon_gbuffer.wgsl`), hemisphere IBL, PCSS soft shadow (`pcss_softness`), view-Z SSAO, Bloom, DoF, AgX tonemapping di `medoid_resolve.wgsl`. Verified: `cargo test -p render-gpu --lib` (**10 passed, 0 failed**).
- **`core/motion`:** Spatial-hash XPBD cloth self-collision (`solve_self_collisions`), `NlaMotionClip` + `evaluate_nla_timeline`, `extract_root_motion`, `extract_particle_render_instances`, `resolve_multi_character_capsule_separation`. Verified: `cargo test -p motion --lib` (**33 passed, 0 failed**).
- **`core/scene-core`, `core/studio-host`, `core/llm-runtime`, `apps/src/components/studio/viewport_tools/`:** `AovChannel` + `CompositorPass::{DepthFog, ObjectMaskGlow}`, `ShotClip` (`fov_track`, `focus_target_entity`, `shake_amplitude`/`shake_frequency_hz`), `scatter_instances_on_mesh`, workspace-isolated `PrefabCatalog`, `UnifiedScene` (`set_viseme_track`, `add_particle_emitter`, `add_material_keyframe`, `set_lookdev_settings`), `UnifiedEditRequest` (`extra_lights`, `lookdev_fx`, `viseme_track`), `rig_studio` (`lookdevFx`, `visemeTrack`), dan `snapGridDelta` / `snapAngleDeg` / `TransformOrientation`. Verified: `cargo test -p scene-core` (**44 passed**), `cargo test -p llm-runtime --lib` (**254 passed**), `cargo test -p studio-host` (**25 passed**).
