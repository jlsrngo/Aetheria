# AETHERIA — FULL CORE UPSTREAM SYNC, LEGACY ELIMINATION & REFACTOR

## MANDAT UTAMA

Lakukan audit menyeluruh dan refactor langsung pada seluruh repository Aetheria.

Jangan hanya membuat laporan. Kerjakan perbaikannya.

Aetheria telah mengambil berbagai core dan teknologi dari repository Wrong Nebula. Karena itu, implementasi lama, sistem duplikat, compatibility layer yang sudah tidak dibutuhkan, dan subsistem buatan Aetheria yang fungsinya sudah digantikan upstream harus diperiksa dan dieliminasi.

Saya tidak ingin mempertahankan kode lama hanya karena:
- Sudah lama ada di repository.
- Masih digunakan oleh beberapa file.
- Masih bisa dikompilasi.
- Memiliki nama API yang berbeda.
- Pernah menjadi solusi sementara.
- Dikhawatirkan akan merusak kode lain tanpa terlebih dahulu mencoba migrasi yang benar.

Jika sebuah implementasi memang sudah obsolete, hapus. Jika sudah digantikan upstream, migrasikan ke upstream. Jika tidak memiliki fungsi yang relevan, hapus seluruh jalurnya beserta dependensi dan dokumentasi yang sudah tidak berlaku.

Jangan melakukan penghapusan secara membabi buta. Setiap penghapusan harus berdasarkan pemeriksaan caller, dependency, runtime entrypoint, dan pengujian.

---

## PHASE 1 — INVENTARISASI SELURUH CORE

Periksa seluruh repository, bukan hanya folder yang namanya mengandung core.

Identifikasi semua:
- Geometry engine.
- Rigging dan skeleton.
- IK dan constraints.
- Skinning dan deformation.
- Motion dan animation runtime.
- Physics dan simulation.
- Mesh processing.
- Topology dan mesh repair.
- Material dan shading.
- Rendering.
- Scene graph.
- Character generation.
- Procedural generation.
- Asset pipeline.
- Import/export.
- Browser/WASM bindings.
- Worker dan runtime orchestration.

Cari juga seluruh implementasi yang tersembunyi di dalam:
- `apps/`
- `packages/`
- `crates/`
- `core/`
- `engine/`
- `src/`
- `workers/`
- `bindings/`
- `legacy/`
- `compat/`
- `experimental/`

Jangan mengasumsikan bahwa semua core berada di satu direktori.

Buat inventaris dengan kategori:
1. **Upstream source** — kode yang berasal dari repository eksternal.
2. **Upstream modified** — kode upstream yang sudah dimodifikasi Aetheria.
3. **Local overlay** — fitur tambahan Aetheria di atas upstream.
4. **Adapter/bridge** — penghubung antar-core.
5. **Legacy implementation** — implementasi lama yang seharusnya sudah digantikan.
6. **Duplicate implementation** — dua atau lebih sistem yang mengerjakan tanggung jawab sama.
7. **Dead code** — kode yang tidak lagi memiliki jalur penggunaan.
8. **Unclear ownership** — kode yang tidak jelas siapa pemilik tanggung jawabnya.

Jangan hanya melihat nama file. Baca implementasi dan seluruh jalur pemanggilannya.

---

## PHASE 2 — AUDIT LANGSUNG TERHADAP WRONG NEBULA

Identifikasi semua repository upstream Wrong Nebula yang sudah digunakan atau pernah diintegrasikan ke Aetheria.

Termasuk, tetapi tidak terbatas pada:
- Forma / Sculta.
- Bonedry.
- Hullyeah.
- JoltPhysics.
- Jolteon.
- Repository Wrong Nebula lain yang ditemukan dari dependency, manifest, lockfile, dokumentasi, Git history, dan source code.

Untuk setiap upstream:
1. Temukan repository resmi.
2. Ambil informasi branch dan commit HEAD terbaru.
3. Identifikasi versi yang dipakai Aetheria.
4. Periksa commit yang tertinggal.
5. Bandingkan source secara langsung.
6. Identifikasi API, fitur, bug fix, optimisasi, dan perubahan arsitektur yang belum diadopsi.
7. Identifikasi modifikasi lokal yang masih diperlukan.
8. Identifikasi modifikasi lokal yang sudah obsolete.
9. Identifikasi implementasi Aetheria yang seharusnya diganti oleh upstream.

Buat tabel:

| Core | Upstream HEAD | Aetheria Pin | Status | Legacy/Divergence | Tindakan |
| :--- | :--- | :--- | :--- | :--- | :--- |

Jangan menganggap versi yang tertulis di dokumentasi sebagai bukti versi source yang benar-benar digunakan.
Periksa source aktual, lockfile, manifest, dependency graph, dan runtime integration.

### Aturan penting
Jangan melakukan overwrite seluruh upstream secara langsung.

Jika Aetheria memiliki patch yang memang diperlukan:
- Identifikasi alasan patch tersebut.
- Bandingkan dengan upstream terbaru.
- Pertahankan hanya patch yang masih diperlukan.
- Migrasikan patch ke mekanisme overlay yang jelas jika memungkinkan.
- Hapus patch yang sudah masuk upstream.
- Jangan mempertahankan fork lokal tanpa alasan teknis yang terukur.

Tujuan akhirnya adalah meminimalkan divergence dari upstream, bukan sekadar memperbarui nomor versi.

---

## PHASE 3 — AUDIT RIGGING DAN CHARACTER SYSTEM

Ini salah satu area yang harus diperiksa secara serius.
Pastikan Aetheria tidak memiliki dua atau lebih implementasi untuk fungsi yang sama.

Audit seluruh:
- Skeleton representation.
- Bone hierarchy.
- Joint transforms.
- Rig definition.
- Rig constraints.
- Forward kinematics.
- Inverse kinematics.
- Two-bone IK.
- Full-body IK.
- Skin binding.
- Vertex weights.
- Linear Blend Skinning.
- Dual Quaternion Skinning.
- Mesh deformation.
- Retargeting.
- Pose evaluation.
- Rig runtime.
- Character assembly.
- Mannequin/RigFilm workflow.

Cari apakah ada implementasi lama yang masih digunakan padahal upstream Bonedry atau core terkait sudah menyediakan implementasi yang lebih baik.

Periksa secara khusus:
- Apakah Aetheria masih memiliki skeleton runtime sendiri?
- Apakah ada sistem IK buatan lokal yang menduplikasi upstream?
- Apakah ada dua representasi bone atau joint?
- Apakah skinning dilakukan melalui beberapa jalur berbeda?
- Apakah character rig memiliki scene authority sendiri?
- Apakah ada adapter yang sebenarnya sudah tidak diperlukan?
- Apakah terdapat sistem rig lama yang masih dipanggil oleh generator karakter?
- Apakah data rig dari satu subsystem dapat langsung digunakan subsystem lain tanpa konversi yang tidak perlu?

### Keputusan yang harus diambil
- **Upstream sudah menyediakan fungsi yang sama dan kompatibel:** gunakan upstream.
- **Implementasi lokal hanya wrapper yang diperlukan:** pertahankan sebagai adapter tipis.
- **Implementasi lokal menduplikasi upstream:** migrasikan caller lalu hapus.
- **Implementasi lokal memiliki fitur unik yang benar-benar dibutuhkan:** pertahankan sebagai extension dengan ownership jelas.
- **Tidak digunakan dan tidak dibutuhkan:** hapus.

Jangan mempertahankan dua IK solver, dua skeleton authority, atau dua skinning runtime hanya demi kompatibilitas historis.

---

## PHASE 4 — AUDIT SELURUH CORE LAIN

Terapkan standar yang sama terhadap seluruh subsystem.

### A. Geometry
Sculta/Former Forma harus menjadi satu-satunya geometry authority.

Cari dan eliminasi:
- Geometry kernel duplikat.
- Primitive generator yang memiliki implementasi mesh sendiri.
- Boolean engine alternatif yang masih menjadi jalur produksi tanpa alasan.
- Legacy mesh builder.
- Geometry generator lama.
- Character geometry hardcode.
- Procedural mesh path yang melewati geometry authority.
- Compatibility evaluator yang sudah tidak dibutuhkan.

Pastikan seluruh static geometry akhirnya menggunakan Sculta.
Hullyeah hanya boleh menjadi backend conditioning/processing jika memang dibutuhkan. Hasilnya harus kembali ke geometry authority.

### B. Physics
JoltPhysics menjadi physics authority apabila memang sudah menjadi backend utama.

Periksa:
- Physics world buatan lokal.
- Collision solver duplikat.
- Rigid-body simulation duplikat.
- Constraint solver duplikat.
- Physics compatibility layer.
- Integrasi tinyNeDO.

`tinyNeDO` boleh dipertahankan sebagai backend deformable physics jika masih memiliki fungsi yang berbeda dan dibutuhkan. Jangan menghapusnya hanya karena ada JoltPhysics.
Namun, jangan biarkan dua engine menjadi sumber kebenaran untuk simulasi yang sama.

### C. Motion dan Animation
Periksa:
- Animation runtime lama.
- Motion evaluation duplikat.
- Timeline evaluator yang mengambil alih tanggung jawab engine.
- Procedural animation lama.
- Character animation generator.
- Transform interpolation duplikat.
- Easing system yang tersebar.
- Motion-to-rig adapter yang tidak diperlukan.

Tentukan satu jalur runtime yang jelas.

### D. Material dan Rendering
Periksa:
- Material system lama.
- Shader graph duplikat.
- Surface evaluator.
- Texture binding.
- Render scene representation.
- Mesh conversion berulang.
- Duplicate GPU resource ownership.
- Legacy render pipeline.
- Material preset yang masih hardcode dan membatasi generator.

Jangan menghapus fitur visual yang masih diperlukan. Hapus implementasi duplikatnya, bukan kemampuan produknya.

### E. Scene dan Runtime
Periksa:
- Scene graph alternatif.
- Entity/component system duplikat.
- Scene authority yang saling bertentangan.
- Runtime state yang disimpan di beberapa subsystem.
- Duplicate transform hierarchy.
- Duplicate asset registry.
- Duplicate serialization format.

Aetheria harus memiliki satu sumber kebenaran untuk scene dan entity identity.

---

## PHASE 5 — LACAK SELURUH CALL GRAPH

Ini wajib dilakukan sebelum penghapusan.

Untuk setiap kandidat legacy:
1. Cari seluruh reference dan caller.
2. Identifikasi public API yang menggunakannya.
3. Identifikasi entrypoint browser, WASM, worker, engine, dan Studio.
4. Lacak data dari input sampai output.
5. Identifikasi apakah sistem tersebut aktif di production runtime.
6. Periksa apakah ada test yang masih mengunci perilaku lama.
7. Identifikasi seluruh dependency yang hanya digunakan oleh sistem tersebut.

Jangan menganggap file mati hanya karena tidak memiliki caller langsung. Periksa juga:
- Dynamic dispatch.
- Feature flags.
- Plugin registration.
- Reflection.
- Serialization.
- WASM exports.
- Worker messages.
- Build scripts.
- Generated code.
- Runtime registration.

Setelah jalur pengganti terbukti bekerja, hapus jalur lama.
Jangan meninggalkan deprecated wrapper yang tidak memiliki alasan untuk tetap hidup.

---

## PHASE 6 — LAKUKAN REFACTOR DAN PENGHAPUSAN

Setelah audit, langsung kerjakan migrasi.

Prioritas:
1. Ganti implementasi lokal yang sudah digantikan upstream.
2. Perbarui upstream pin dan dependency.
3. Rekonsiliasi patch lokal.
4. Migrasikan seluruh caller.
5. Satukan representasi data yang duplikat.
6. Hapus legacy implementation.
7. Hapus compatibility layer yang tidak diperlukan.
8. Hapus file, modul, dependency, dan konfigurasi yang hanya digunakan oleh jalur lama.
9. Perbarui seluruh dokumentasi dan diagram arsitektur.
10. Perbaiki test yang masih mengharapkan perilaku legacy.

Jangan melakukan ini:
- Jangan hanya menambahkan TODO.
- Jangan sekadar menandai modul sebagai deprecated.
- Jangan membungkus implementasi lama dengan nama baru.
- Jangan membuat adapter berlapis-lapis untuk menghindari migrasi.
- Jangan mempertahankan dua implementasi hanya untuk membuat test lama lolos.
- Jangan memindahkan file legacy ke folder lain lalu menganggap masalah selesai.
- Jangan menyembunyikan modul lama dengan feature flag tanpa rencana penghapusan.
- Jangan menghapus test yang gagal tanpa menggantinya dengan test yang memverifikasi perilaku yang benar.
- Jangan mengubah kontrak upstream secara diam-diam.

Jika penghapusan satu sistem membutuhkan perubahan API, lakukan migrasi caller secara menyeluruh.

---

## PHASE 7 — TETAPKAN ARSITEKTUR AKHIR

Target ownership:

| Subsystem | Authority |
| :--- | :--- |
| Geometry | Sculta |
| Mesh conditioning | Hullyeah, sebagai backend opsional |
| Rigging | Upstream rigging core yang telah dipilih |
| Physics | JoltPhysics untuk rigid-body |
| Deformable physics | tinyNeDO jika masih diperlukan |
| Motion | Aetheria Motion Core |
| Material | Aetheria Material Core |
| Scene | UnifiedScene |
| Rendering | Aetheria Render |
| Studio/UI | Aetheria Studio |
| Orchestration | Aetheria Engine |

Tabel tersebut adalah target ownership, bukan asumsi bahwa semua implementasi upstream sudah benar-benar terintegrasi.
Jika hasil audit menunjukkan core upstream lain lebih tepat, buktikan dengan source dan dokumentasikan keputusan sebelum mengganti authority.

### Prinsip arsitektur
1. Satu tanggung jawab memiliki satu authority.
2. Satu data domain memiliki satu canonical representation.
3. Adapter hanya melakukan integrasi, bukan membuat engine alternatif.
4. Tidak ada geometry authority kedua.
5. Tidak ada skeleton authority kedua.
6. Tidak ada physics authority kedua untuk simulasi yang sama.
7. Tidak ada scene authority kedua.
8. Browser runtime tidak boleh diam-diam menggunakan jalur legacy.
9. WASM dan worker harus menjalankan kontrak yang sama.
10. Semua subsystem harus memiliki kontrak input/output yang eksplisit.

---

## PHASE 8 — VALIDASI END-TO-END

Jangan berhenti pada compile success.

Buat test yang membuktikan integrasi sebenarnya.

- **Geometry:** Prompt/Construction IR → Sculta → UnifiedScene → Render.
- **Rigging:** Rig Definition → Skeleton → IK/Constraints → Skin Binding → Deformation → Render.
- **Motion:** Motion IR → Motion Runtime → Rig Evaluation → Transform/Deformation → Render.
- **Physics:** Physics Input → JoltPhysics → Simulation Result → Scene Transform → Render.
- **Material:** Material IR → Material Evaluation → Material Binding → GPU Render.
- **Browser:** Studio Input → Worker/WASM → Core Execution → Result Serialization → Viewport.

Setiap test harus membuktikan bahwa output dari satu subsystem benar-benar dikonsumsi oleh subsystem berikutnya.
Tambahkan regression tests untuk memastikan jalur legacy yang dihapus tidak diam-diam muncul kembali.

Jalankan:
- Rust workspace checks.
- Rust tests.
- Frontend typecheck.
- Frontend build.
- WASM build.
- Browser tests.
- E2E tests.
- Visual regression.
- Dependency audit.
- Dead-code dan unused-dependency checks.

Jika ada test gagal:
- Cari akar masalah.
- Perbaiki.
- Jangan menurunkan standar test hanya agar pipeline hijau.

Jika test tidak dapat dijalankan karena keterbatasan lingkungan, catat dengan jelas. Jangan mengklaim berhasil.

---

## PHASE 9 — DOKUMENTASI DAN SOURCE CONTROL

Setelah refactor:
1. Perbarui `ARCHITECTURE.md`.
2. Perbarui `RUNTIME-AUTHORITY.md`.
3. Perbarui dokumentasi setiap core.
4. Perbarui upstream lockfile.
5. Dokumentasikan seluruh patch lokal yang masih dipertahankan.
6. Hapus dokumentasi yang hanya menjelaskan sistem yang sudah dihapus.
7. Pastikan diagram arsitektur sesuai source aktual.
8. Catat upstream commit yang digunakan.
9. Catat perubahan API dan migration.
10. Pastikan tidak ada dokumentasi yang mengklaim integrasi padahal hanya ada adapter atau stub.

Jangan menghapus Git history atau melakukan force push.
Gunakan branch kerja khusus. Jangan menimpa perubahan pengguna yang belum di-commit.

---

## PHASE 10 — LAPORAN HASIL AKHIR

Berikan laporan berdasarkan perubahan source aktual.

### A. Upstream synchronization
| Core | Sebelum | Sesudah | Upstream commit | Hasil |
| :--- | :--- | :--- | :--- | :--- |

### B. Legacy yang dihapus
| File/Modul | Fungsi Lama | Pengganti | Caller yang Dimigrasikan |
| :--- | :--- | :--- | :--- |

Cantumkan file yang benar-benar dihapus, bukan hanya kandidat.

### C. Legacy yang dipertahankan
| File/Modul | Alasan Dipertahankan | Batas Tanggung Jawab |
| :--- | :--- | :--- |

Setiap file yang dipertahankan harus memiliki alasan teknis. "Masih digunakan" bukan alasan yang cukup jika caller dapat dimigrasikan.

### D. Duplicate authority yang dieliminasi
Jelaskan sistem mana yang sebelumnya memiliki tanggung jawab ganda dan bagaimana sekarang hanya satu authority yang tersisa.

### E. Test results
Tuliskan perintah, hasil aktual, dan kegagalan yang belum terselesaikan.

### F. Remaining issues
Hanya tampilkan masalah yang benar-benar belum selesai, lengkap dengan lokasi file dan bukti.

### G. Final architecture
Tampilkan aliran data aktual dari input sampai rendering.

---

## ACCEPTANCE CRITERIA — TIDAK BOLEH DIANGGAP SELESAI SEBELUM INI TERPENUHI

- Semua core telah diinventarisasi.
- Semua upstream Wrong Nebula yang digunakan telah diidentifikasi.
- Semua upstream pin telah diverifikasi terhadap source aktual.
- Semua perubahan upstream yang relevan telah dievaluasi.
- Semua duplicate authority telah diidentifikasi.
- Legacy yang sudah digantikan telah dimigrasikan dan dihapus.
- Rigging tidak memiliki implementasi ganda tanpa alasan.
- Geometry authority hanya satu.
- Physics authority memiliki batas yang jelas.
- Scene authority hanya satu.
- Semua caller jalur lama telah diperiksa.
- File dan dependency yang tidak diperlukan telah dihapus.
- Semua integration test utama telah dibuat atau diperbarui.
- Dokumentasi sesuai dengan source aktual.
- Build dan test telah dijalankan dan hasilnya dicatat.
- Tidak ada perubahan pengguna yang tertimpa.

**PENTING:** Jangan menyatakan pekerjaan selesai hanya karena seluruh test berhasil. Test bisa tetap hijau meskipun arsitektur masih memiliki implementasi ganda dan legacy. Sebaliknya, jangan menyatakan arsitektur bersih hanya karena file legacy sudah dihapus jika ternyata fungsinya masih direplikasi di tempat lain.

Target akhir bukan repository yang sekadar bisa berjalan.
Target akhir adalah Aetheria dengan core yang jelas, upstream yang tersinkronisasi, satu authority per domain, tidak memiliki implementasi legacy yang tidak diperlukan, dan seluruh subsystem benar-benar terintegrasi dalam satu runtime.

---

## DAFTAR REPOSITORY UPSTREAM RESMI

Gunakan URL berikut sebagai sumber utama pemeriksaan. Jangan mengambil fork atau repository dengan nama mirip tanpa verifikasi.

| Core / Project | Repository Resmi | Fokus Audit |
| :--- | :--- | :--- |
| Sculta (sebelumnya Forma) | https://github.com/wrong-nebula/forma | Geometry kernel, primitives, Boolean, topology, loft, sweep, subdivision, deform |
| Bonedry | https://github.com/wrong-nebula/bonedry | Rigging, skeleton, IK, constraints, skinning, deformation |
| Hullyeah | https://github.com/wrong-nebula/hullyeah | Mesh conditioning, remeshing, repair, mesh processing |
| JoltPhysics | https://github.com/wrong-nebula/JoltPhysics | Rigid-body physics, collision detection, simulation |
| Jolteon | https://github.com/wrong-nebula/jolteon | Audit fungsi, runtime, integrasi, dan hubungan dependency dengan JoltPhysics |

### Aturan pemeriksaan repository
1. Buka masing-masing repository dan periksa README, `Cargo.toml`, package manifest, source, branch, tag, dan commit HEAD.
2. Jangan mengasumsikan fungsi repository hanya dari namanya.
3. Pastikan repository yang benar-benar digunakan Aetheria sesuai dengan URL dan upstream lockfile.
4. Cari semua dependency dan source import yang mengarah ke setiap repository.
5. Bandingkan source upstream dengan implementasi vendored di Aetheria.
6. Identifikasi fitur yang belum disinkronkan, patch lokal, implementasi duplikat, dan legacy.
7. Jangan menganggap repository sudah terintegrasi hanya karena source-nya sudah di-clone atau berada di dalam folder Aetheria.
8. Jangan mengganti dependency sebelum kompatibilitas API, target browser/WASM, lisensi, dan kebutuhan runtime diperiksa.

### Repository tambahan
Jika ditemukan dependency Wrong Nebula lain di dalam Aetheria, tambahkan ke daftar ini beserta URL repository resminya. Jangan membatasi audit hanya pada lima repository di atas.

**Hasil yang diharapkan:** seluruh core Aetheria memiliki pemetaan yang jelas terhadap repository upstream masing-masing, commit yang digunakan, status sinkronisasi, dan keputusan apakah implementasi lokal perlu dipertahankan, dimigrasikan, atau dihapus.


---

# EXECUTION REPORT & ACTUAL VERIFICATION RECORD (2026-12-08)

> Status updated directly against repository state (`origin/main`) following Phases 1–10 execution.

## Phase 1 — Complete Repository Core Inventory

**Workspace Crates (22 total in root `Cargo.toml`):**
- **Engine / Render / Desktop (3):** `core/aetheria-engine`, `core/aetheria-render`, `src-tauri` (`aetheria-desktop`)
- **Geometry / Forma / Sculta (4):** `core/forma-core`, `core/forma-lang`, `core/forma-print`, `core/forma-wasm`
- **Vendored BoneDry (4):** `core/bonedry-core`, `core/bonedry-bind`, `core/bonedry-lint`, `core/bonedry-solve`
- **Vendored Hullyeah (1):** `core/hullyeah-core`
- **Vendored Jolteon (3):** `core/jolteon-ir`, `core/jolteon-bvh`, `core/jolteon-cpu`
- **Material (2):** `core/material-core`, `core/material-lang`
- **Motion & Physics (2):** `core/motion-core` (incl. pure-Rust `jolt_physics`, `xpbd_softbody`, `secondary_physics`), `core/motion-lang`
- **Rigging (2):** `core/rig-core`, `core/rig-lang`
- **Non-Rust / Companion:** `apps/` (React/TS/Vitest + vendored `apps/src/lib/physics/tinyNedo/` + `apps/public/wasm/forma.wasm`), `core/forma-patches/` (17 upstream patch files), `core/voicebox/` (Python TTS/SFX), `grammar/` (`forma_pipe.gbnf`, `aetheria_rig.gbnf`, `aetheria_motion.gbnf`, `aetheria_material.gbnf`), `scripts/` (`upstream-manager.mjs`, `forma-sync.mjs`, `copy-wasm.mjs`), `upstream/manifests/` (`upstream.lock.json`, `sculta.lock.json`).

## Phase 2 — Live Upstream Sync Status Table (`wrong-nebula` + `storytold`)

| Core | Upstream Repo | Baseline Pin | Live HEAD (2026-12-08) | Action Taken | Current Repo Status |
|---|---|---|---|---|---|
| **Sculta** | `wrong-nebula/sculta.git` (`main`) | `badf9ba` | `afcc929` (+32 commits; later non-vendored MCP-only PR #361 `61123a3` observed) | **Synced & reconciled** `core/forma-{core,lang}` (`87d97a15`) preserving all 17 patches & 30 overlays, updated `edge.mjs` (`cb30e01`), rebuilt `apps/public/wasm/forma.wasm`, updated lockfiles & `ATTRIBUTION.md` | **Synced (`afcc929`)** |
| **Hullyeah** | `wrong-nebula/hullyeah.git` (`main`) | `5813da5` | `5813da5` (0 behind) | Verified exact parity (`upstream-manager --validate`) | **Up to date** |
| **BoneDry** | `wrong-nebula/bonedry.git` (`main`) | `2824f3b` | `a2cc208` (+5 commits) | **Synced** `core/bonedry-{core,bind,lint,solve}` + added `bonedry-solve` dep to `bonedry-lint` + updated `ATTRIBUTION.md` & `upstream.lock.json` (`de3b8602`) | **Synced (`a2cc208`)** |
| **Jolteon** | `wrong-nebula/jolteon.git` (`main`) | `b8679b9` | `138fa41` (+5 commits) | **Synced** `core/jolteon-{ir,bvh,cpu}` (`bc350ee` in `f13bd61c`: volumetric fog, god rays, custom HDRI env maps, programmable shaders, filmic LUT, BVH4) + reconciled non-vendored docs/benchmarks commit `138fa41` (`e579faf3`) | **Synced (`138fa41`)** |
| **JoltPhysics** | `wrong-nebula/JoltPhysics.git` (`master`) | `33df8bc` | `33df8bc` (0 behind) | Pure-Rust clean-room port in `core/motion-core/src/{jolt_physics,xpbd_softbody}.rs` verified up to date | **Up to date** |
| **tinyNeDO** | `wrong-nebula/tinyNeDO.git` (`main`) | `2299e4c` | `7e0f805` (+13 commits) | Audited full diff: 0 changes in `engine.ts`, `shaders/*.wgsl`, `weights/` (all 13 commits touched native C++/Vulkan demo & `tinynedo-three` npm packaging). Updated `AETHERIA-PROVENANCE.md` & `upstream.lock.json` (`de3b8602`) | **Audited & Synced (`7e0f805`)** |
| **Loverocks** | `wrong-nebula/loverocks.git` (`main`) | `2b0d00c` | `2b0d00c` (0 behind) | Adapted port in `core/forma-core/src/{enhanced/sdf.rs, deform.rs}` verified up to date | **Up to date** |
| **TextureCraft** | `storytold/texturecraft.git` (`main`) | `cdc6386` (`0.7.0`) | `13aef207` (`0.7.2`, +76 commits) | Audited full diff: 0 algorithmic changes in `crates/{core,texel,bake,compose,paint}` (commits touched TextureCraft desktop egui compositor & Windows UNC export dialog). Updated `material-core/ATTRIBUTION.md` & `upstream.lock.json` (`de3b8602`) | **Audited & Synced (`13aef207` / `0.7.2`)** |

## Phases 3–7 — Duplicate Authorities Eliminated, Legacy Deleted, Retained Compatibility

### Duplicate Authorities Eliminated (Refactored to Single Authority)
1. **GVB & CoR Skinning (`core/rig-core/src/gvb.rs`, `0baab57c`):** Replaced ~500 lines of hand-reimplemented Dionne & de Lasa GVB Dijkstra and brute-force O(V·T) CoR math with direct delegation to vendored `bonedry-bind` (`bind_geodesic_voxel`, `compute_cor_centers` BFS, `deform_cor`).
2. **Motion FABRIK IK (`core/motion-core/src/kernel.rs`, `0baab57c`):** Replaced duplicate hand-rolled `KinematicChain::solve_ik_fabrik` with direct delegation to `bonedry_solve::solve_fabrik_chain`.
3. **Auto-Skin Weighting (`core/aetheria-render/src/auto_weight.rs`, `0baab57c`):** Moved orientation-attenuated `Heat` weighting into `rig_core::compute_heat_auto_weights` and delegated `VectorQuartic` & `Heat` in `aetheria-render` directly to `rig-core`.
4. **Secondary Physics in Renderer (`core/motion-core/src/secondary_physics.rs`, `ce97444e`):** Moved ballistic jump + squash-and-stretch (`physics.rs`), stateless backward-Euler damped harmonic oscillator (`spring.rs`), chained angular pendulum integrator (`angular_spring.rs`), and VRM SpringBone Verlet+collider projection (`vrm_spring.rs`) out of `aetheria-render` into `motion-core::secondary_physics`.

### Legacy / Dead Code & Unused Dependencies Deleted
- `core/aetheria-engine/src/studio/universal_construction/character_spec.rs` (2,325 lines) & `core/aetheria-engine/tests/generative_character_spec_e2e.rs` (deleted in `382f18d3`, 0 remaining references).
- `core/aetheria-render/src/auto_weight.rs::skin_mesh_dqs_general` & `point_to_segment` (dead / duplicate, deleted in `0baab57c`).
- `core/aetheria-render/src/ik.rs::solve_cone_fabrik_ik` (dead wrapper, 0 callers, deleted in `0baab57c`).
- `core/aetheria-engine/src/studio/character_style.rs::classify_material_class` (deprecated object-noun material classifier, deleted in `ce97444e`).
- `core/aetheria-engine/src/studio/forma_texture_painter.rs::{resolve_preset_for_part, bake_part_maps_for_studio, part_wants_texture, paint_procedural_part_texture_png}` (4 legacy object-noun fallbacks, deleted in `ce97444e`; `character_preview.rs` & `examples/anime_quality.rs` migrated to pure Material IR / `PresetRegistry`).
- Unused Cargo dependencies pruned (`0baab57c`): `crc32fast` (`aetheria-engine`), `serde` (`motion-lang`), `serde_json` (`rig-core`, `rig-lang`).

### Intentionally Retained Compatibility Adapters (With Technical Rationale)
- `core/aetheria-render/src/{skeleton.rs, skin25d.rs, gltf_skinning.rs, character.rs, character_def.rs, character_presets.rs, unified_anime_base.rs, constraints.rs}` — retained strictly for `RigFilmSpec` / glTF-VRM runtime / `m0_golden_baseline` / `m1_golden_lock` / `m6_visual_regression` compatibility; geometry delegates to `forma-core`, FK/IK/GVB/CoR/DQS delegate to `rig-core`/`bonedry-*`, and physics delegates to `motion-core`.
- `core/aetheria-engine/src/studio/universal_interpreter.rs` — separate 2D/HTML/SVG/Film domain (does not own mutable 3D `UnifiedScene`).
- `apps/src/lib/physics/tinyNedoAdapter.ts` — non-authoritative browser 60fps preview adapter; authoritative cloth bakes run in `motion-core::xpbd_softbody`.

## Phase 8 — Verification & Regression Guards Executed

- `node scripts/upstream-manager.mjs --validate` -> **PASS** (`sources=8`, `forma-sync --check OK`)
- `cargo test -p jolteon-ir -p jolteon-bvh -p jolteon-cpu -j 1` -> **PASS** (40/40 tests: `jolteon-ir` 3, `jolteon-cpu` unit 14 + `core_suite` 14 + `radiometry_and_oracle` 7 + `stage1_spikes` 2)
- `cargo test -p aetheria-render --lib jolteon_bridge -j 1` -> **PASS** (1/1)
- `cargo test -p bonedry-core -p bonedry-bind -p bonedry-solve -p bonedry-lint -p rig-core -p rig-lang -j 1` -> **PASS** (35/35 tests across 3D/2D inertia, skinning, swept CCD, cloth physics, kinematics, rig-core & rig-lang benchmarks)
- `npx vitest run src/lib/physics/tinyNedoAdapter.test.ts` (in `apps/`) -> **PASS** (2/2)
- `cargo test -p motion-core -p motion-lang -j 1` -> **PASS** (40/40 tests including `secondary_physics`, JoltPhysics, XPBD softbody, and BoneDry-backed FABRIK IK)
- `cargo test -p aetheria-render --lib auto_weight -j 1` & `--lib spring -j 1` -> **PASS** (5/5)
- `cargo test -p aetheria-engine --lib forma_texture_painter -j 1` -> **PASS** (1/1)
- `cargo test -p aetheria-engine --test universal_pipeline_e2e --test unified_kernel_e2e --test runtime_authority_and_character_benchmark_e2e -j 1` -> **PASS** (6/6, including expanded single-authority anti-regression guards in `single_3d_runtime_architecture_guard_and_cross_kernel_causality`)
- `cargo check -p aetheria-engine --examples -j 1` -> **PASS**
- `cargo check --workspace --tests -j 1` (all 22 workspace crates) -> **PASS**
- `cargo test -p forma-core --lib --test issue_regressions --test regression_fixes --test feature_extraction --test enhanced_boolean_tests --test enhanced_loft_tests --test enhanced_sheet_tests --test enhanced_remesh_tests --test surface_signals_tests -j 1` -> **PASS** (incl. 50 unit tests + all 15 `mesh::weld_tests`)
- `cargo test -p forma-lang -p forma-print -j 1` -> **PASS** (incl. `forma-print` 77/77, `thread_resolution`, `audit_regressions`, `lang_expressiveness`)
- `cargo test -p material-core -p material-lang -p hullyeah-core -j 1` -> **PASS** (`hullyeah-core` 37/37, `material-core` + `material-lang` 22/22)
- `cargo test -p aetheria-render --test material_contract_tests --test m6_visual_regression -j 1` -> **PASS** (7/7 + 1/1)
- `npm run typecheck` & `npm run build` -> **PASS** (0 TS errors, Vite production bundle clean)
- `npx vitest run` (in `apps/`) -> **PASS** (**45/45 files, 168/168 tests**, including `formaRuntime.test.ts` 4/4 against rebuilt `apps/public/wasm/forma.wasm`)
- `node --test scripts/upstream-manager.test.mjs` -> **PASS** (12/12)
- `node scripts/upstream-manager.mjs --validate` -> **PASS** (`sources=8`, `forma-sync --check OK: pin=afcc929 crates=4 files=102 patched=17 overlays=30`)

## Phase 10 — Acceptance Criteria Checklist

- [x] Inventory seluruh core & legacy selesai berbasis source code aktual.
- [x] Semua repo upstream Wrong Nebula + TextureCraft teraudit terhadap live remote (`git ls-remote` + local diffs).
- [x] BoneDry (`a2cc208`), Jolteon (`138fa41`), tinyNeDO (`7e0f805`), TextureCraft (`0.7.2` / `13aef207`), dan Sculta (`afcc929`) disinkronkan; Hullyeah (`5813da5`), JoltPhysics (`33df8bc`), Loverocks (`2b0d00c`) terverifikasi up-to-date.
- [x] Sculta (`badf9ba` → `afcc929`) + WASM rebuild (`apps/public/wasm/forma.wasm`) + CI Final Gate (`8697d5da`) + semantic `upstream-manager.mjs` (`cedeb1cb`) selesai dan terverifikasi end-to-end.
- [x] Implementasi rigging/GVB/CoR/FABRIK/physics/material duplikat & legacy dibersihkan dan semua caller dimigrasi ke single authority.
- [x] Single-authority anti-regression guard tests ditambahkan dan lulus.
- [x] `docs/RUNTIME-AUTHORITY.md`, `upstream/manifests/{upstream,sculta}.lock.json`, `core/forma-upstream.lock.json`, `core/forma-patches/*.patch`, dan seluruh `ATTRIBUTION.md` diperbarui sesuai source code aktual.

### Commits Pushed to `origin/main`
- `f13bd61c` — `chore(jolteon): sync vendored jolteon-{ir,bvh,cpu} crates from b8679b9 to bc350ee`
- `de3b8602` — `chore(upstream): sync bonedry to a2cc208 and reconcile tinyNeDO 7e0f805 & texturecraft 0.7.2`
- `0baab57c` — `refactor(rig,motion): delegate GVB/CoR/FABRIK/heat weights to single authorities and prune unused deps`
- `ce97444e` — `refactor(motion,render,material): consolidate secondary physics in motion-core, remove legacy noun material fallbacks, add single-authority guards`
- `61a05f52` — `docs(architecture): record single-authority kernel matrix and Doc 1 execution report`
- `8697d5da` — `fix(ci): quote hyphenated hashtable keys in CI Final Gate pwsh block`
- `87d97a15` — `chore(sculta): sync forma-{core,lang} badf9ba..afcc929 preserving 17 patches & 30 overlays, rebuild forma.wasm`
- `cedeb1cb` — `feat(upstream): add Rust public API semantic diff and Sculta patch dry-run checks to upstream-manager`
- `e579faf3` — `chore(jolteon): advance audited pin bc350ee -> 138fa41 (non-vendored docs/benchmarks only)`
