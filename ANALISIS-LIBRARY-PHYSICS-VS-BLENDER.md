# Analisis Physics Engine Aetheria vs Blender & Evaluasi Library (`rapier3d`, Bullet, Mantaflow, OpenVDB, FFTW)

Dokumen ini merangkum posisi implementasi physics & simulation Aetheria saat ini (`core/motion`), perbandingan langsung dengan [`dimforge/rapier`](https://github.com/dimforge/rapier) (`rapier3d`), serta perbandingan skala library C/C++ di Blender (`Bullet Physics`, `Mantaflow`, `OpenVDB`, `FFTW`) untuk menentukan bagian mana yang sebaiknya memakai crate pure-Rust dan bagian mana yang tetap dikembangkan internal.

---

## 1. Kondisi Physics Aetheria Saat Ini (`core/motion`)

Dari pembacaan kode sumber `core/motion/Cargo.toml`, `core/motion/src/core/sim/`, dan `LAPORAN-STATUS-PARITAS-PHYSICS.md`:

- **Dependensi eksternal (`core/motion/Cargo.toml`)**: saat ini hanya menggunakan `geometry`, `rigging`, `glam`, dan `serde` (tidak menggunakan `rapier`, `parry`, `rustfft`, maupun binding C++ eksternal).
- **Arsitektur saat ini (`docs/MOTION.md`)**: mengutamakan solusi **pure-Rust dan WASM-safe** (`JoltPhysicsSystem`, `XpbdSoftBodyConfig`, `fluid_liquid.rs`, `volume_sim.rs`, `ocean.rs`, `particle_hair.rs`, `boids.rs`, `dynamicpaint.rs`, `force_fields.rs`, `fracture.rs`, `pointcache.rs`).
- **Mengapa kemampuan nyatanya masih jauh dari produksi animasi Blender?**
  1. Banyak kernel ditulis ulang dari nol sampai tahap **MVP / aproksimasi yang lulus unit test internal**, belum sampai skala produksi visual film/animasi.
  2. **Belum ada uji parity langsung 1:1 melawan render & simulasi Blender** (berbeda dengan Geometry & Grease Pencil yang sudah diaudit langsung terhadap Blender).
  3. Sejumlah fitur lanjutan masih berstatus parsial/tertunda (mis. `Texture3D` realtime upload di GPU, *dispatch endpoint* UI penuh, solver Jacobi & surface-nets vs PCG/Multigrid & Marching Cubes, serta deforming skinned-mesh collision terintegrasi penuh).

---

## 2. Perbandingan: Rigid-Body Internal (`jolt_physics`) vs `dimforge/rapier` (`rapier3d`)

Folder `core/motion/src/core/sim/jolt_physics/` bukan binding ke C++ JoltPhysics, melainkan solver pure-Rust buatan internal (`JoltPhysicsSystem`).

| Aspek | Punya Kita Sekarang (`jolt_physics`) | `dimforge/rapier` (`rapier3d` + `parry3d`) |
|---|---|---|
| **Bahasa & Target** | Pure Rust, WASM-safe (`glam` + `serde`) | Pure Rust, WASM-safe (`@dimforge/rapier3d`), lisensi Apache-2.0 |
| **Narrowphase antar shape** | **Parsial**: pasangan seperti `ConvexHull vs ConvexHull`, `ConvexHull vs Box/Capsule/Mesh`, dan `Cylinder/Cone vs Box/Capsule` **belum ada narrowphase-nya (return `None`)** (`collision.rs` baris 366–368). | **Penuh** untuk semua pasangan shape melalui **GJK/EPA + SAT penuh**. |
| **`TriangleMesh` Collision** | Selain `Sphere` & `Capsule` (mis. `Box vs TriangleMesh` atau `Mesh vs Mesh`), fallback menjadi **AABB bounding-box saja** (`collision.rs` baris 328–365). | **Akurat per segitiga dengan BVH (`QBvh`)**, bukan kotak AABB. |
| **Box vs Box & Stacking** | SAT baru memeriksa 6 *face axes* (tanpa 9 *edge×edge cross axes*) dan hanya menghasilkan **1 titik kontak** per pasangan (`collision.rs` baris 242–270). | **Persistent multi-point contact manifold** + *warm-starting* + *TGS sub-stepped solver* (tumpukan jauh lebih stabil). |
| **Broadphase & Performa** | Loop kuadratik **`O(N²)`** (`step.rs` baris 175–176), single-threaded. | **BVH broadphase + island solver** + opsi **SIMD** & **multi-threading**. |
| **Continuous Collision (CCD)** | Mengandalkan pembagian substep (`10..240` substep pada `step.rs` baris 19–22). | **CCD bawaan** untuk mencegah objek berkecepatan tinggi menembus dinding tipis. |
| **Convex Decomposition** | *VHACD-lite*: 1 hull per komponen terhubung tanpa analisis konkavitas voxel (`shape.rs` baris 77–80). | Compound/convex/trimesh matang (tetap bisa dipadukan dengan VHACD bila perlu dekomposisi). |
| **Cakupan domain animasi** | Terhubung langsung ke `UnifiedScene`, `JoltWorldSnapshot` scrubbing, `Motion-IR`, dan `rigging`. | **Hanya** rigid-body, joints, ragdoll, character controller dasar, dan query (`raycast`/`shapecast`). **Tidak** menggantikan cloth, hair, fluid, smoke, boids, ocean, atau timeline. |

**Kesimpulan bagian ini:**
Untuk **rigid-body, ragdoll tabrakan mesh arbitrer, stacking, CCD, dan performa ratusan/ribuan benda**, `rapier3d` jauh lebih matang daripada `jolt_physics` internal. Namun jika diadopsi ke `core/motion`, `rapier3d` hanya bertindak sebagai backend rigid-body otoritatif tunggal (memenuhi aturan satu owner di `AGENTS.md`), bukan sebagai pengganti seluruh kernel `core/motion`.

---

## 3. Skala Library C/C++ Blender vs Kelayakan Tulis Ulang di Rust

Angka ukuran codebase di bawah adalah perkiraan skala upstream masing-masing proyek sumber terbuka untuk memberi gambaran kompleksitasnya:

| Library | Bahasa Asli | Perkiraan Ukuran Codebase | Kompleksitas Utama | Layak Ditulis Ulang di Pure Rust? | Rekomendasi untuk Aetheria |
|---|---|---|---|---|---|
| **FFTW** ([`FFTW/fftw3`](https://github.com/FFTW/fftw3)) | C (+ generator OCaml) | ~100k – 150k+ LOC | Codegen OCaml menghasilkan ribuan *codelets* SIMD ter-unroll untuk segala ukuran DFT (termasuk prima). | **Tidak efisien** jika meniru codegen-nya; algoritmanya sudah standar. | **Pakai crate pure-Rust ([`rustfft`](https://github.com/ejmahler/RustFFT))** sebagai backend FFT (jauh lebih cepat & akurat untuk Ocean/Audio dibanding radix-2 tulis tangan). |
| **Bullet Physics** ([`bulletphysics/bullet3`](https://github.com/bulletphysics/bullet3)) | C++ | ~200k – 300k LOC | Banyak *floating-point edge cases* pada GJK/EPA, *multi-point manifold*, *island sleeping*, *constraints*, dan CCD agar simulasi stabil di adegan kompleks. | **Tidak efisien tulis ulang dari nol** bila mengejar kualitas produksi cepat. | **Gunakan [`rapier3d`](https://github.com/dimforge/rapier)** (100% pure Rust, Apache-2.0, WASM-safe) untuk menggantikan backend rigid-body `jolt_physics` internal jika siap meng-upgrade fondasi rigid-body. |
| **OpenVDB** ([`AcademySoftwareFoundation/openvdb`](https://github.com/AcademySoftwareFoundation/openvdb)) | C++ (TBB, Blosc/Zstd) | ~150k – 250k LOC | Tree hierarkis sparse lock-free, metaprogramming C++ berat, NanoVDB, ratusan operator VFX. | **Hanya intinya saja** (tree sparse 8³ brick, advection/filter SDF, read/write `.vdb`). | **Lanjutkan & perkuat intinya di Rust** (sudah ada grid sparse 8³ & read/write `.vdb` dasar di `core/geometry`), tidak perlu menyalin seluruh 250k LOC C++. |
| **Mantaflow** ([`tum-pbs/mantaflow`](https://github.com/tum-pbs/mantaflow)) | C++ / Python | ~30k – 50k LOC | Dirancang ringkas: grid MAC, FLIP/APIC transfer, solver tekanan Poisson (CG/Multigrid), level-set advection & meshing. | **Sangat layak** — paling realistis diimplementasikan penuh di Rust karena skalanya fokus. | **Pertahankan & upgrade di `core/motion`**: naikkan solver Jacobi → **PCG/Multigrid**, surface-nets → **Marching Cubes**, wavelet/dissolve aproksimasi → formulasi akurat, dan uji langsung melawan Blender. |

---

## 4. Keputusan Penggantian: Pakai Crate Pure-Rust vs Tulis/Upgrade Internal

Agar pengembangan jauh lebih cepat dan hasilnya stabil untuk produksi animasi, komponen matematis dasar diganti ke crate **pure-Rust & WASM-safe** yang sudah matang di `crates.io`, sementara solver spesifik animasi & fluid (yang skalanya terkelola dan belum ada library Rust-nya) disempurnakan langsung di Rust:

| Komponen / File Saat Ini | Status / Pengganti yang Dipilih | Nama Crate (`crates.io`) | Alasan Teknis & Kepatuhan `AGENTS.md` |
|---|---|---|---|
| **Rigid-Body, Joints, Ragdoll & Narrowphase** (`jolt_physics/`) | **Ganti backend internal** | [**`rapier3d`**](https://github.com/dimforge/rapier) + [**`parry3d`**](https://github.com/dimforge/parry) | 100% pure Rust, Apache-2.0, WASM-safe; langsung menutup celah BVH broadphase, GJK/EPA, Box-Box manifold, & CCD. `JoltPhysicsSystem` dipertahankan sebagai adapter publik tunggal (tetap 1 backend otoritatif; hindari `jolt-physics-rs` C++ FFI agar bebas toolchain C++/CMake). |
| **FFT Ocean & Audio** (`ocean.rs`, audio DSP) | **Ganti FFT radix-2 tulis tangan** | [**`rustfft`**](https://github.com/ejmahler/RustFFT) + [**`realfft`**](https://github.com/HEnquist/realfft) + [**`ndrustfft`**](https://github.com/preiter93/ndrustfft) | Runtime SIMD otomatis (AVX/SSE/NEON/WASM), ukuran array arbitrer termasuk prima, 50% lebih hemat untuk sinyal real (`realfft`). |
| **Liquid Surface Meshing** (`fluid_liquid.rs`: *naive surface-nets*) | **Ganti / Upgrade ke Marching Cubes** | [**`isomesh`**](https://github.com/dark-incorporated/isomesh) (`isomesh-gpu`) atau Marching Cubes internal | `isomesh` mendukung `no_std` + jalur `wgpu` (`isomesh-gpu`) untuk ekstraksi isosurface `phi` ke triangle mesh yang lebih halus & tajam. |
| **Sparse Volume & `.vdb` I/O** (`core/geometry`, `volume_sim.rs`) | **Evaluasi adopsi parsial / perkuat internal** | [**`brodo`**](https://github.com/akahmys/brodo), [**`vdb-rs`**](https://github.com/Traverse-Research/vdb-rs), [**`nanovdb-rs`**](https://github.com/ototoi/nanovdb-rs) | Dapat dipakai untuk format `.vdb`/`.nvdb` & layout 4-level (32³→16³→8³) bila lebih matang dibanding sparse brick 8³ internal. |
| **Liquid FLIP/APIC & Gas Smoke** (`fluid_liquid.rs`, `volume_sim.rs`) | **Tetap ditulis & ditingkatkan di Rust** | — *(acuan upstream: [`tum-pbs/mantaflow`](https://github.com/tum-pbs/mantaflow))* | Skala Mantaflow relatif kecil (~30k–50k LOC) & kerangka dasar sudah ada. Fokus upgrade: **Jacobi → PCG/Multigrid**, adveksi **MacCormack/BFECC**, wavelet turbulence akurat, & upload `Texture3D` GPU. |
| **Cloth & Hair Animasi Karakter** (`xpbd_softbody.rs`, `particle_hair.rs`) | **Tetap di `core/motion` + dibantu BVH query** | Dibantu query BVH [**`parry3d`**](https://github.com/dimforge/parry) | Rapier tidak menangani cloth/hair anime anti-tembus mesh karakter ber-armature. Tetap pakai solver XPBD/VBD internal dengan **deforming skinned-mesh BVH collision** & *self-collision*. |

---

## 5. Opsi Alur Pengembangan (Repo Terpisah vs Repo Aetheria)

- **Opsi A — Repo Terpisah Sejak Awal (cocok untuk kernel matematis mandiri, mis. `mantaflow-rs`):**
  - API hanya memakai tipe netral (`&[[f32; 3]]`, indeks segitiga, grid), terisolasi penuh dari workspace Aetheria, compile/test hitungan detik, dan mudah diuji 1:1 melawan Blender/Mantaflow C++.
  - Saat matang, di-import ke `core/motion` **menggantikan** solver lama (bukan berjalan berdampingan).
- **Opsi B — Monorepo Aetheria di Branch Fitur + Ekstrak via `git subtree push`:**
  - Cocok untuk modul yang langsung menyentuh `rigging`, `UnifiedScene`, dan `core/render-gpu`.
  - Karena **diff-aware CI (`PR #5`)** sudah aktif, perubahan terfokus di 1 crate (mis. `core/motion`) tidak lagi memicu job frontend maupun Grease Pencil.
  - Jika nanti ingin diterbitkan sebagai library terpisah, sub-folder mandiri tetap dapat di-push beserta history-nya memakai `git subtree push --prefix=<folder> <remote> main`.

---

## 6. Peta Prioritas untuk Produksi Animasi 3D

1. **Cloth & Hair Animasi Karakter Anti-Tembus (Prioritas Visual Tertinggi)**
   - Memperkuat solver **XPBD / VBD** (`xpbd_softbody.rs`, `particle_hair.rs`) dengan **deforming skinned-mesh BVH collision** per subframe (karakter bergerak + shape keys), *self-collision* stabil, pin/goal weight, dan *keyframe ↔ physics blending + PointCache bake*.
2. **Migrasi Backend Rigid-Body ke `rapier3d` + `parry3d`**
   - Menghapus keterbatasan fallback AABB `TriangleMesh`, narrowphase `None` pada `ConvexHull`/`Cylinder`/`Cone`, dan broadphase `O(N²)`, sekaligus membuka reuse BVH query dari `parry3d`.
3. **Upgrade FFT (`rustfft`) & Mantaflow-Class Fluid/Smoke + GPU Render**
   - Mengganti FFT radix-2 dengan `rustfft`/`realfft`, menaikkan solver tekanan ke **PCG/Multigrid**, mengganti *surface-nets* ke **Marching Cubes** (`isomesh`), serta menuntaskan upload `Texture3D` & instancing di `core/render-gpu`.
4. **Verifikasi Parity Langsung Melawan Blender**
   - Setiap peningkatan fisika diuji pada adegan animasi nyata (mis. *dam break* air, kepulan asap, kain di atas karakter bergerak, tumpukan rigid body) dan dibandingkan langsung terhadap output Blender.

---

## 7. Daftar Link Repository & Crates

### A. Library Referensi Upstream (C / C++)
- **Bullet Physics (`bullet3`)**: https://github.com/bulletphysics/bullet3
- **Mantaflow**: https://github.com/tum-pbs/mantaflow
- **OpenVDB**: https://github.com/AcademySoftwareFoundation/openvdb
- **FFTW**: https://github.com/FFTW/fftw3

### B. Crate Pure-Rust Pengganti / Pendukung (`crates.io`)
- **`rapier3d`** (Rigid-Body 3D): https://github.com/dimforge/rapier | https://crates.io/crates/rapier3d
- **`parry3d`** (Collision & BVH Queries): https://github.com/dimforge/parry | https://crates.io/crates/parry3d
- **`rustfft`** (1D Complex FFT SIMD): https://github.com/ejmahler/RustFFT | https://crates.io/crates/rustfft
- **`realfft`** (Real↔Complex FFT): https://github.com/HEnquist/realfft | https://crates.io/crates/realfft
- **`ndrustfft`** (N-D FFT & DCT `ndarray`): https://github.com/preiter93/ndrustfft | https://crates.io/crates/ndrustfft
- **`isomesh`** (Marching Cubes / `isomesh-gpu`): https://github.com/dark-incorporated/isomesh | https://crates.io/crates/isomesh
- **`brodo`** (Sparse VDB 4-level Pure Rust): https://github.com/akahmys/brodo | https://crates.io/crates/brodo
- **`vdb-rs`** (OpenVDB `.vdb` Reader): https://github.com/Traverse-Research/vdb-rs | https://crates.io/crates/vdb-rs
- **`nanovdb-rs`** (NanoVDB `.nvdb` Reader): https://github.com/ototoi/nanovdb-rs | https://crates.io/crates/nanovdb-rs

---

## 8. Aturan Penghapusan Kode & Backend Lama (Anti Dual-Engine)

Sesuai aturan wajib di `AGENTS.md` (**Fix-at-the-owner / Zero Competing Engines**) dan lint workspace `dead_code = "deny"` di [Cargo.toml](file:///f:/JS/Aetheria/Cargo.toml#L26-L31), mengganti ke library baru **tidak boleh menyisakan solver lama sebagai cadangan atau kode mati**:

1. **Dilarang `dual-solver` atau toggle fallback permanen**
   - Jangan menambahkan flag seperti `use_rapier: bool` sambil membiarkan solver internal lama tetap aktif/dikompilasi. Satu fitur hanya boleh punya **1 backend otoritatif**.
2. **Daftar kode lama yang wajib dihapus saat migrasi masing-masing bagian:**
   - **Migrasi Rigid-Body → `rapier3d` + `parry3d`:**
     - **Hapus** implementasi solver/collision/broadphase manual lama di `core/motion/src/core/sim/jolt_physics/` (`collision.rs`, `contact.rs`, `step.rs`, `joint.rs`, *VHACD-lite* di `shape.rs`).
     - **Pertahankan hanya** *wrapper/adapter* tipis & tipe kontrak publik (`JoltPhysicsSystem`, `Motion-IR`, bridge `UnifiedScene`) yang kini mendelegasikan langsung ke `rapier3d`, agar `scene-core` & `llm-runtime` tetap stabil.
   - **Migrasi FFT (`ocean.rs` / audio) → `rustfft` / `realfft` / `ndrustfft`:**
     - **Hapus** fungsi FFT radix-2 tulis tangan di `ocean.rs` dan ganti langsung pemanggilnya ke `rustfft`/`realfft`.
   - **Migrasi Liquid Surface Meshing (`fluid_liquid.rs`) → `isomesh` / Marching Cubes:**
     - **Hapus** jalur *naive surface-nets* setelah Marching Cubes aktif dan terverifikasi.
   - **Integrasi crate terpisah (mis. `mantaflow-rs` atau VDB crate):**
     - **Hapus** solver Jacobi / aproksimasi lama di `fluid_liquid.rs` / `volume_sim.rs` (atau kode duplikat di repo ini) begitu modul baru menggantikannya.
3. **Syarat sebelum PR migrasi dianggap selesai:**
   - `cargo check --workspace --tests` lolos bersih tanpa melanggar `dead_code = "deny"` / `unused_imports = "deny"`.
   - Seluruh unit/integration test `motion` & `scene-core` lulus langsung di atas backend baru (bukan mock/fallback lama), dan hasilnya dibandingkan terhadap skenario referensi Blender.
