# Blueprint Penyatuan & Perapihan Arsitektur Aetheria

**Tanggal:** 9 Desember 2026  
**Tujuan:** Merapikan arsitektur internal Aetheria menjadi **satu kesatuan engine produksi animasi terpadu** (gaya `DNA` + `Depsgraph` Blender) sambil **tetap mempertahankan kontrak komunikasi LLM deklaratif** (`ConstructionIr`, `Forma-Pipe`, `Rig-Pipe`, `Universal Motion IR`, `Material IR`, dan `grammar/*.gbnf`).

---

## 1. Prinsip Desain: Deklaratif di Luar, Terpadu di Dalam

| Lapisan | Pendekatan | Alasan |
|---|---|---|
| **Antarmuka LLM & Studio (Luar)** | **Tetap seperti sekarang** (kontrak deklaratif ala Sculta + JSON/IR + GBNF) | Jauh lebih hemat token, anti-halusinasi indeks vertex/face (`FaceSelector`/`EdgeSelector`/`LineageId`), deterministik, dan transaksional dibanding script imperatif ala `bpy` Blender. |
| **Runtime & Memori Engine (Dalam)** | **Disatukan jadi 1 kesatuan** (ala `DNA` + `Depsgraph` Blender di sekitar `UnifiedScene`) | Menghilangkan biaya konversi bolak-balik antar-crate, menghentikan rebuild penuh saat ada edit kecil, dan menyatukan pipeline 3D + Rig + Physics + Audio + Video dalam satu graf evaluasi. |

---

## 2. Kondisi Saat Ini yang Membuat Arsitektur Terasa Terpecah

Berdasarkan struktur workspace (`Cargo.toml`, `core/aetheria-engine/src/engine/`):

1. **Fragmentasi 21 Crate & 5 Adapter Bridge (`core/aetheria-engine/src/engine/bridges/`):**
   - Data harus melewati adapter eksplisit: `forma_bridge.rs`, `hullyeah_bridge.rs`, `rig_core_bridge.rs`, `jolteon_bridge.rs`, `glb_reader.rs`.
   - Satu objek yang sama mengalami konversi struktur berulang: `forma_core::PolyMesh` (`f64`, Z-up) → tipe mesh `hullyeah-core` → `rig_core` / `bonedry` → `motion_core` (Y-up `f32`) → `aetheria_render::MeshData` / `DirectJolteonPart`.
2. **Konversi Sistem Koordinat di Batas Bridge:**
   - `forma-core`, `ConstructionIr`, dan `RigSkeleton` memakai **Z-up**; `aetheria-render`, glTF `.glb`, `Jolteon`, `JoltPhysics`, dan `XpbdSoftBody` memakai **Y-up** (`z_up_to_y_up` di `forma_bridge.rs`).
3. **Evaluasi Pipeline Masih Cenderung Sekuensial / Rebuild:**
   - Perubahan kecil pada satu bagian (misalnya geser pose, ubah material, atau tweak 1 komponen) masih berisiko mengevaluasi ulang tahap yang sebenarnya tidak berubah.
4. **Pemisahan Overlay demi Sync Upstream (`scripts/forma-sync.mjs`, `scripts/upstream-manager.mjs`):**
   - `core/forma-core/src/enhanced/*` (17 modul) dan `core/forma-patches/` (17 file patch) dipisahkan dari kode dasar Sculta hanya agar tetap kompatibel dengan `wrong-nebula/sculta`, padahal arah produk akhir Aetheria (animasi film lengkap + audio + shader anime) berbeda dari fokus CAD/CLI upstream.

---

## 3. Arsitektur Target: 1 Kesatuan Engine di Bawah Kontrak IR

```text
[ LLM / Studio UI ]
   |  (Tetap: ConstructionIr, Forma-Pipe, Rig-Pipe, Motion IR, Material IR, *.gbnf)
   v
[ UnifiedScene Core (1 Data Model "DNA" + 1 Evaluasi "Depsgraph") ]
   |-- Geometry & Conditioning (Forma + Hullyeah terpadu)
   |-- Rigging & Deformation (BoneDry + Rig Core + Blendshapes)
   |-- Motion, Physics & Audio (Motion Core + Jolt + XPBD + Voicebox)
   |-- Material & Lookdev (Material Core + Surface Signals)
   v
[ Render & Export Leaves ]
   |-- aetheria-render (wgpu GPU real-time, tetap pure leaf)
   |-- jolteon-cpu (offline path tracer)
   +-- video_export.rs (FFmpeg H.264/AAC MP4 & GLB export)
```

### Tiga Pilar Penyatuan Internal

1. **Unified Scene Data ("DNA" Tunggal)**
   - Tetapkan satu struktur scene & aset kanonik di `UnifiedScene` (`core/aetheria-engine/src/engine/unified_scene.rs`) yang memegang kepemilikan buffer bersama (posisi, normal, tangent, UV, skin weights, material slots, skeleton pose, physics state, audio tracks).
   - **Seragamkan konvensi internal:** pertimbangkan penyeragaman orientasi/koordinat internal atau simpan metadata *canonical frame* satu kali agar bridge tidak lagi melakukan konversi `PolyMesh <-> MeshData` berulang di setiap frame animasi.
   - Gunakan *canonical mesh view* (read-only slice / `Arc`-backed buffer) agar Hullyeah, Rig, Material Baker, dan Jolteon membaca memori yang sama tanpa duplikasi alokasi.

2. **Incremental Dependency Graph ("Depsgraph")**
   - Ubah `UnifiedScene` dari eksekutor berurutan menjadi graf dependensi berbasis **node dirty flags & hash deterministik** (memanfaatkan `mesh_deterministic_hash` di `forma-core/src/enhanced/mod.rs`):
     - **Edit Material / StylePack:** hanya jalankan ulang stage Material Bake + update texture GPU, **tanpa** menyentuh Forma/Hullyeah/Rig/Physics.
     - **Edit Pose / Keyframe / Audio Timing:** hanya evaluasi ulang Bone Transform + Skinning + Cloth/Jolt + Camera + GPU vertex upload, **tanpa** rebuild geometri/UV.
     - **Edit Geometri 1 Komponen (`part_id`):** hanya re-condition (`Hullyeah`) & re-bind (`Rig`) komponen terdampak, bukan seluruh karakter/scene.

3. **Sinkronisasi Timeline Animasi Penuh (3D + Audio + Kamera)**
   - Satukan evaluasi frame `UnifiedScene::evaluate(t)` agar menggerakkan dalam satu *tick* deterministik:
     - `RigSystem` & `MotionCore` (`dt = 1/60s`),
     - `JoltPhysics` & `XpbdSoftBody`,
     - kurva kamera & parameter shader (`NprV3Settings` / `VisualStyleSpec`),
     - sinkronisasi *lip-sync* / event SFX dari `core/voicebox/`.

---

## 4. Tabel Perubahan Nama & Konsolidasi Folder/Crate

Targetnya adalah mengubah 21 crate terfragmentasi menjadi struktur yang jelas peran teknisnya (bukan nama vendor acak), sambil menjaga `core/render-gpu` tetap sebagai *pure-leaf* `wgpu` crate.

### A. Konsolidasi Folder di `core/`

| Folder/Crate Saat Ini | Peran Sebenarnya | Usulan Nama & Struktur Baru | Catatan Teknis |
|---|---|---|---|
| `forma-core/` (termasuk `src/enhanced/`), `forma-lang/`, `forma-print/`, `forma-wasm/`, `forma-patches/` | Modeling, sculpt, boolean, parser pipe/DSL, audit 3D print, wrapper WASM | **`core/geometry/`**<br>├─ `src/core/` (inti + `enhanced/` dilebur)<br>├─ `src/lang/` (parser & session)<br>├─ `src/print/` (opsional feature)<br>└─ `wasm/` (`cdylib` → `geometry.wasm`) | `forma-patches/` dihapus setelah putus sync `wrong-nebula/sculta`. Nama internal `forma*` diganti `geometry*` (`apps/src/lib/geometry/`, `geometry.wasm`). `wasm/` tetap sub-crate agar build Windows tidak menghasilkan `.dll`. |
| `hullyeah-core/` | Mesh repair, quad retopo, remesh, UV unwrap/pack, collision hull | **`core/conditioning/`** *(atau **`core/retopo/`**)* | Dipertahankan terpisah tipis atau digabung sebagai modul `geometry::conditioning` jika ingin `core/` lebih ringkas lagi. |
| `bonedry-core/`, `bonedry-bind/`, `bonedry-solve/`, `bonedry-lint/`, `rig-core/`, `rig-lang/` | Skeleton, GVB, CoR, DQS/LBS, IK/FK, lint rig, parser rig | **`core/rigging/`**<br>├─ `src/core/` (skeleton, solver, skinning, lint)<br>└─ `src/lang/` (parser & eval rig) | Menghapus duplikasi boundary antara 4 crate `bonedry-*` dan 2 crate `rig-*`. |
| `motion-core/`, `motion-lang/` | Keyframe, locomotion, JoltPhysics, XPBD cloth, particles, parser motion | **`core/motion/`**<br>├─ `src/core/` (world, jolt, xpbd, interpolation)<br>└─ `src/lang/` (parser Motion IR) | Menyatukan evaluasi gerak, fisika kaku, dan kain dalam 1 crate. |
| `material-core/`, `material-lang/` | Material IR DAG, procedural textures, 3D baking, paint, parser material | **`core/material/`**<br>├─ `src/core/` (IR, procedural, bake, paint)<br>└─ `src/lang/` (parser Material IR) | Tetap CPU-only deterministik; hasil map dikirim ke `render-gpu` & `render-cpu`. |
| `jolteon-ir/`, `jolteon-bvh/`, `jolteon-cpu/` | BVH4 spatial raycast & offline CPU path tracer (`path_cycles.rs`, `fast_eevee.rs`) | **`core/render-cpu/`** *(atau `core/raytracer/`)* | Menyatukan IR, BVH4, dan evaluator path-tracing dalam 1 crate. |
| `aetheria-render/` | Pure GPU renderer (`wgpu` + 7 shader WGSL anime/PBR) | **`core/render-gpu/`** *(atau tetap `core/aetheria-render/`)* | **Wajib tetap pure-leaf** tanpa dependency domain kernel. |
| `voicebox/` | TTS (Kokoro ONNX), SFX synthesis, storyboard audio mixer | **`core/audio/`** *(atau tetap `core/voicebox/`)* | Dibungkus API konsisten untuk lip-sync & mixer timeline. |
| `aetheria-engine/` *(bagian `session/`, `provider/`, `bridge/`, `cred_store/`, `mcp/`, `tool/`)* | Otak Agent/LLM, tool calling, manajemen sesi & provider | **`core/llm-runtime/`** *(atau **`core/agent-runtime/`**)* | **Dipisah** dari kode 3D agar boundary AI vs Engine 3D jelas. |
| `aetheria-engine/src/engine/` | `UnifiedScene` (`DNA` + `Depsgraph`), `construction/`, `style_pack`, `video_export` | **`core/scene-core/`** *(atau tetap `core/aetheria-engine/` khusus 3D)* | Menjadi pusat data `DNA` & graf evaluasi `Depsgraph` yang mengikat semua engine. |
| `aetheria-engine/src/{studio,engine_endpoints,http_guard,server_auth,desktop}/` | Axum HTTP server, auth, streaming media, desktop shell | **`core/studio-host/`** *(atau di dalam `src-tauri/` / binary host)* | Memisahkan layer web server/IPC dari inti 3D & LLM runtime. |

---

## 5. Tabel Folder & Modul Baru (Ada di Blender, Belum Ada di Aetheria)

Folder/modul di bawah ini melengkapi celah fungsional agar arsitektur 1 kesatuan Aetheria mampu menandingi alur produksi Blender:

| Padanan di Blender | Kondisi di Aetheria Saat Ini | Saran Nama & Lokasi Folder/Modul | Tugas Utama |
|---|---|---|---|
| `source/blender/depsgraph/` | Logika evaluasi masih menyebar di `unified_scene.rs` | **`core/scene-core/src/depsgraph/`** | Graf dependensi inkremental + *dirty flags* (`geom_rev`, `uv_rev`, `rig_rev`, `mat_rev`, `pose_rev`) agar edit kecil tidak rebuild seluruh scene. |
| `source/blender/modifiers/` | `forma-lang/src/pipeline.rs` eksekusi linear | **`core/geometry/src/modifiers/`** | Modifier stack non-destruktif (bevel, mirror, subsurf, solidify, lattice) yang parameternya bisa diubah ulang tanpa kehilangan *lineage*. |
| `blenkernel/key.cc` (Shape Keys) | Belum ada di `rig-core` / `bonedry-*` | **`core/rigging/src/shapekeys/`** | Blendshapes ekspresi wajah (sinkron `audio/` lip-sync) + *pose-driven corrective shapes* untuk menjaga volume sendi. |
| `source/blender/compositor/` | `aetheria-render` langsung output frame; tidak ada node pass pasca-render | **`core/scene-core/src/compositor/`** *(atau di `render-gpu` pass)* | Penggabungan pass (diffuse, shadow, Z-depth, outline, bloom, LUT/color grading) sebelum masuk encoder video. |
| `source/blender/sequencer/` (VSE) | `video_export.rs` baru pipa frame + audio linear ke FFmpeg | **`core/scene-core/src/sequencer/`** | Multi-shot timeline, potong/transisi kamera, layering klip animasi & track audio sebelum export MP4. |
| `source/blender/blenlib` + `asset` (Datablocks & Asset Library) | `studio/assets.rs` & `film/project_registry.rs` per-proyek | **`core/scene-core/src/datablocks/`** *(atau `asset_library/`)* | Sistem ID/instancing datablock terpusat (reuse mesh, rig, action clip, material lintas scene tanpa duplikasi buffer). |
| `source/blender/editors/` (Gizmo, Sculpt, Weight/Tex Paint, Curve) | `apps/src/components/studio/` baru preview & `MotionEditorSuite.tsx` | **`apps/src/components/studio/viewport_tools/`** | Alat manipulasi langsung di viewport (gizmo translate/rotate/scale, sculpt brush, weight paint, texture paint) yang menulis balik ke IR backend. |
| `blenkernel/gpencil` *(Opsional)* | `motion-core/src/visual_effects.rs` terbatas | **`core/geometry/src/stroke_fx/`** *(atau di `scene-core`)* | Garis vektor 2D di ruang 3D (efek tebasan, speed-line, outline ekspresi anime) untuk memperkuat target #1 *Smooth Anime Film*. |

---

## 6. Contoh Tree Folder Target

Berikut gambaran struktur folder Aetheria setelah konsolidasi crate, pemisahan `llm-runtime` vs `scene-core`, serta penambahan modul ala Blender:

```text
E:\JS\Aetheria\
├── grammar/                         # [tetap kompatibel] GBNF kontrak LLM (bisa alias ke nama baru belakangan)
├── docs/                            # [tetap] Kontrak arsitektur & domain (diperbarui pasca-Fase 4)
├── src-tauri/                       # [tetap] Tauri v2 desktop shell
├── apps/                            # Frontend Studio UI (React + TypeScript + WebGL/wgpu bridge)
│   ├── public/
│   │   └── wasm/
│   │       └── geometry.wasm        # [RENAME dari forma.wasm]
│   └── src/
│       ├── components/
│       │   ├── studio/
│       │   │   ├── StudioPreview.tsx
│       │   │   ├── RigStudioPanel.tsx
│       │   │   ├── UnifiedCharacterStudioPanel.tsx
│       │   │   ├── RigMannequinModal.tsx
│       │   │   ├── Timeline.tsx
│       │   │   ├── timeline/        # MotionEditorSuite.tsx, curve editor
│       │   │   └── viewport_tools/  # [BARU] Gizmo 3D, sculpt brush, weight paint, tex paint
│       │   └── workstation/         # Panel chat agent, explorer, editor
│       └── lib/
│           └── geometry/            # [RENAME dari lib/forma/] Worker & loader geometry.wasm
│
└── core/
    ├── geometry/                    # [KONSOLIDASI] Eks forma-* (core + enhanced + lang + print + wasm)
    │   ├── Cargo.toml
    │   ├── src/
    │   │   ├── lib.rs
    │   │   ├── core/                # [eks core + enhanced] PolyMesh f64, boolean, sculpt, loft, sheet, sweep, sdf, bvh, surface_signals
    │   │   ├── modifiers/           # [BARU] Modifier stack non-destruktif ala Blender
    │   │   ├── stroke_fx/           # [BARU, opsional] 2D-in-3D anime vector strokes (Grease Pencil)
    │   │   ├── lang/                # [eks lang] Parser pipe DSL, transactional session, workflow
    │   │   └── print/               # [eks print] DFM audit, 3MF/STEP print (feature-gated)
    │   └── wasm/                    # [eks wasm] Wrapper cdylib -> apps/public/wasm/geometry.wasm
    │
    ├── conditioning/                # [RENAME dari hullyeah-core] (atau gabung ke geometry/conditioning)
    │   ├── Cargo.toml
    │   └── src/                     # repair, quad retopo, voxel remesh, uv pack, hull, ao/bake
    │
    ├── rigging/                     # [KONSOLIDASI] Eks bonedry-* + rig-core + rig-lang
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs
    │       ├── core/                # Skeleton, GVB, CoR, twist, colliders, IK/FK/FABRIK, DQS/LBS, constraints, skin_metrics, lint
    │       ├── shapekeys/           # [BARU] Facial blendshapes + pose-driven corrective shapes
    │       └── lang/                # [eks rig-lang] Parser & evaluator rig script
    │
    ├── motion/                      # [KONSOLIDASI] Eks motion-core + motion-lang
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs
    │       ├── core/                # SimulationWorld, interpolation, JoltPhysics, ragdoll, XPBD cloth, particles
    │       └── lang/                # [eks motion-lang] Parser Universal Motion IR
    │
    ├── material/                    # [KONSOLIDASI] Eks material-core + material-lang
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs
    │       ├── core/                # Material IR DAG, procedural, noise3d, 3D baker, paint, presets
    │       └── lang/                # [eks material-lang] Parser Material-Pipe
    │
    ├── render-cpu/                  # [KONSOLIDASI] jolteon-{ir,bvh,cpu}
    │   ├── Cargo.toml
    │   └── src/                     # BVH4 spatial query, fast_eevee, path_cycles, bsdf, postfx
    │
    ├── render-gpu/                  # [RENAME dari aetheria-render] Tetap PURE-LEAF (wgpu + WGSL)
    │   ├── Cargo.toml               # Nol dependency ke geometry/rigging/motion/material
    │   └── src/
    │       ├── renderer.rs          # gbuffer_pass, camera, oklab, render_settings
    │       └── shaders/             # toon, toon_gbuffer, shadow_depth, shadow_25d, outline, dll.
    │
    ├── audio/                       # [RENAME dari voicebox] TTS, SFX, lip-sync & mixer
    │   ├── voicebox_engine.py
    │   ├── sfx_engine.py
    │   ├── storyboard_mixer.py
    │   └── models/
    │
    ├── scene-core/                  # [PISAH dari aetheria-engine/src/engine] Pusat DNA & Depsgraph
    │   ├── Cargo.toml
    │   └── src/
    │       ├── unified_scene.rs     # State scene kanonik ("DNA" tunggal)
    │       ├── construction/        # Semantic ConstructionIr & planner
    │       ├── depsgraph/           # [BARU] Graf dependensi inkremental & dirty flags
    │       ├── datablocks/          # [BARU] Asset/datablock instancing & cache terpusat
    │       ├── compositor/          # [BARU] Node pass pasca-render (bloom, Z-depth, LUT)
    │       ├── sequencer/           # [BARU] Multi-shot timeline, transisi & mux audio-video
    │       ├── lookdev/             # style_pack, material_painter, character_style
    │       └── video_export.rs      # Native FFmpeg H.264/AAC pipe
    │
    ├── llm-runtime/                 # [PISAH dari aetheria-engine] Khusus AI/Agent & Tooling
    │   ├── Cargo.toml
    │   └── src/
    │       ├── session/             # Agent loop, job_registry, subagent, snapshots
    │       ├── provider/            # LLM provider adapters & catalog
    │       ├── tool/                # rig_studio, universal_motion, film_audio, codemode, dll.
    │       ├── mcp/                 # MCP stdio & HTTP server
    │       └── bridge/              # Local-CLI bridge & cred_store
    │
    └── studio-host/                 # [PISAH dari aetheria-engine] HTTP Server & Host IPC
        ├── Cargo.toml
        └── src/
            ├── studio/              # Axum routes (/api/studio/unified/*), media_stream, assets
            ├── http_guard.rs        # Origin/auth guard
            └── desktop/             # Window & native OS integration
```

> **Ringkasnya:**
> - Dari **21 crate** di `core/` menyusut menjadi **11 unit jelas peran** (bahkan `conditioning/` bisa ikut masuk `geometry/` kalau mau **10 unit**).
> - `core/forma-patches/` hilang sepenuhnya karena sudah menyatu ke `core/geometry/`.
> - **Kontrak luar (`grammar/`, tool LLM, API Studio)** tetap stabil sementara jeroan engine jadi rapi dan siap dikembangkan menuju kapabilitas penuh Blender.

---

## 7. Panduan Eksekusi & Playbook Rename Anti-Rusak

Prinsip wajib: **jangan ubah kontrak luar dulu (HTTP API `/api/studio/*`, nama tool LLM `rig_studio`/`universal_motion`, IPC Tauri, dan file `grammar/*.gbnf`) saat merapikan struktur Rust internal.**

### Aturan Main Supaya Aplikasi Tidak Patah
1. **Satu batch = satu area + satu kali edit `Cargo.toml` per batch** (mengikuti `AGENTS.md`: hindari edit `Cargo.toml` berulang-ulang tanpa batch jelas karena memicu rebuild penuh).
2. **Gunakan pola *Shim / Re-export (`pub use`)* selama transisi:**
   - Saat memindahkan kode (misal `forma-lang` → `core/geometry/src/lang/`), biarkan crate lama tetap ada sebentar sebagai pembungkus `pub use geometry::lang::*;`.
   - Pastikan seluruh workspace compile hijau dulu, baru ganti import `use forma_lang::` menjadi `use geometry::lang::` bertahap, lalu hapus crate shim.
3. **Cek seluruh titik referensi non-Rust sebelum rename crate atau binary:**
   - `Cargo.toml` (root workspace members)
   - `src-tauri/Cargo.toml` (referensi `aetheria-engine`)
   - `package.json` (`build:wasm`, `start`, `dev:desktop`, `dev:engine`, `build:engine`, `check:rs`, `test:engine`)
   - `scripts/copy-wasm.mjs` (hardcode path `target/.../forma_wasm.wasm` -> `apps/public/wasm/forma.wasm`)
   - `scripts/forma-sync.mjs`, `scripts/upstream-manager.mjs`, `upstream/manifests/*.json`
   - `core/aetheria-engine/tests/runtime_authority_and_character_benchmark_e2e.rs` (guard test yang mengecek daftar nama crate)
   - `docs/ARCHITECTURE.md` dan `docs/*.md`

### Urutan Langkah Eksekusi Paling Aman

| Fase | Pekerjaan | Risiko | Verifikasi Wajib |
|---|---|---|---|
| **Fase 0 — Freeze Sync** | Hentikan ketergantungan sync `scripts/forma-sync.mjs` / `upstream-manager.mjs` (arsipkan atau matikan hook CI sync), pertahankan `ATTRIBUTION.md` & lisensi `GPL-3.0-or-later`. | Nol (hanya kebijakan & tooling sync) | `cargo check --workspace --tests` |
| **Fase 1 — Pisah Internal `aetheria-engine`** | Di dalam `core/aetheria-engine/src/`, pisahkan bersih batas dependency antara `llm_runtime` (`session`, `provider`, `tool`, `mcp`), `scene_core` (`engine/`), dan `studio_host` (`studio/`, `http_guard`, `desktop/`) **sebelum** memecah jadi crate terpisah. | Rendah | `cargo check --workspace --tests` + `npm run test:engine` |
| **Fase 2 — Tambah `depsgraph` & `datablocks` di `UnifiedScene`** | Bangun graf dirty-flag inkremental & buffer berbagi di `scene_core` (`unified_scene.rs`) tanpa mengubah nama crate dulu. | Rendah–Sedang | `cargo test -p aetheria-engine` + test karakter E2E |
| **Fase 3 — Lebur `*-lang` & `forma-*` via Shim** | Lebur `forma-lang` + `forma-print` + `enhanced/` + `forma-patches/` ke `core/geometry/` (`src/core/`, `src/lang/`, `src/print/`, `wasm/` -> `geometry.wasm`). Lakukan hal sama (`src/core/` + `src/lang/`) untuk `rigging`, `motion`, dan `material`. Update `scripts/copy-wasm.mjs`, `package.json`, dan `apps/src/lib/geometry/`. | Sedang | `cargo check --workspace --tests`, `npm run build:wasm`, `npm run test:fast` |
| **Fase 4 — Rename Crate & Pecah `llm-runtime` / `scene-core`** | Setelah batas modul bersih, rename folder crate (`core/geometry`, `core/conditioning`, `core/rigging`, `core/motion`, `core/material`, `core/render-cpu`, `core/render-gpu`, `core/audio`, `core/llm-runtime`, `core/scene-core`, `core/studio-host`), update `Cargo.toml`, `src-tauri/Cargo.toml`, `package.json`, dan guard test. | Sedang (perubahan `Cargo.toml` massal — lakukan sekaligus dalam 1 batch rapi) | `cargo check --workspace --tests`, `npm run build:wasm`, `npm run typecheck`, `npm run test:fast` |
| **Fase 5 — Bangun Modul Blender yang Hilang & `viewport_tools/`** | Tambah `modifiers/`, `shapekeys/`, `compositor/`, `sequencer/`, dan alat interaktif `apps/src/components/studio/viewport_tools/` di atas arsitektur baru yang sudah rapi. | Terkendali (per fitur) | Unit test crate terkait + Playwright spec Studio |

---

## 8. Checklist & Status Eksekusi (Selesai: Fase 0–5)

- [x] Pastikan seluruh kontrak input LLM (`ConstructionIr`, `Forma-Pipe`, `Rig-Pipe`, `Universal Motion IR`, `Material IR`) & file `grammar/*.gbnf` tidak berubah *breaking*.
- [x] Pastikan `core/render-gpu` tetap menjadi *pure-leaf* `wgpu` crate tanpa import domain kernel.
- [x] **Fase 0–5 selesai berurutan:** Freeze Sync (`1f166c0`), pemisahan internal + `depsgraph` & `datablocks` (`1bac977`), lebur `forma-*` / `*-lang` via shim (`7c6ef47`), konsolidasi penuh 11-unit `core/` (`audio`, `conditioning`, `geometry`, `llm-runtime`, `material`, `motion`, `render-cpu`, `render-gpu`, `rigging`, `scene-core`, `studio-host`), serta modul Fase 5 (`geometry::{modifiers,stroke_fx}`, `rigging::shapekeys`, `scene_core::{compositor,sequencer}`, `apps/src/components/studio/viewport_tools/`).
- [x] Perbarui `docs/ARCHITECTURE.md`, `docs/RUNTIME-AUTHORITY.md`, dan `core/studio-host/tests/runtime_authority_and_character_benchmark_e2e.rs` bersamaan dengan **Fase 4 & Fase 5**.
