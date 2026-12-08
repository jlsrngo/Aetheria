# Universal Pipeline Gap Audit — Single Universal Path & 8-Engine Wiring

**Tanggal:** 2026-12-08  
**Baseline Commit:** `b93a13d` (`main`, pasca-sync `wrong-nebula/sculta@badf9ba`)  
**Kontrak Rujukan:** [`ARCHITECTURE.md`](ARCHITECTURE.md), [`CONSTRUCTION.md`](CONSTRUCTION.md), [`FORMA.md`](FORMA.md), [`MATERIAL.md`](MATERIAL.md), [`RIG.md`](RIG.md), [`MOTION.md`](MOTION.md), [`RENDER.md`](RENDER.md), [`STUDIO.md`](STUDIO.md)

---

## 1. Ringkasan Eksekutif & Prinsip Arsitektur (Tanpa Jalur Khusus Karakter)

Sesuai kontrak [`ARCHITECTURE.md`](ARCHITECTURE.md) dan [`CONSTRUCTION.md`](CONSTRUCTION.md), Aetheria **tidak boleh memiliki jalur atau mesin pembuatan objek khusus karakter** yang terpisah dari jalur Universal. Seluruh objek — baik karakter, pakaian, aksesori, tumbuhan, kendaraan, senjata, maupun arsitektur — harus mengalir melalui **satu pipeline Universal tunggal**:

```text
Intent (User / AI / Construction Planner)
  └─> ConstructionIr / Forma-Pipe (bebas memakai seluruh primitif, surface, sculpt, boolean, modifier)
        └─> Forma / Sculta (forma-core + enhanced + Loverocks SDF/sculpt)
              └─> Hullyeah (conditioning: repair, remesh, quadrify, fairing)
                    └─> Material Core / TextureCraft (UV unwrap, raytraced AO/maps, anchored decals, PBR/toon)
                          └─> Rig Core / BoneDry (arbitrary skeleton, GVB skinning, IK, hygiene lint)
                                └─> Motion Core / JoltPhysics / XPBD (+ tinyNeDO WebGPU cloth)
                                      └─> UnifiedScene (single runtime authority)
                                            └─> Render (AetheriaWgpu NprV2/V3 & JolteonCpu)
```

### Temuan Utama
1. **Secara infrastruktur jembatan, 7 dari 8 engine sudah tersambung ke `UnifiedScene`**, namun sebagian besar masih bersifat **pasif / opt-in** (tidak berjalan otomatis saat objek dibangun) atau **belum diekspos ke pembuat bentuk di hulu**.
2. **Keberadaan jalur khusus karakter (`character_spec.rs` + `from_character_spec` + legacy `character_preview.rs` / `unified_anime_base.rs`) justru menjadi bottleneck utama kualitas visual:**
   - Memecah eksekusi menjadi **3 jalur paralel yang tidak sinkron**.
   - Membatasi karakter ke ~15 slot *loft/sweep* elips kaku dengan `modifiers: vec![]` (0% memakai `subsurf`, `deform`/sculpt, `solidify`, `bevel`, `boolean`, `remesh`, `vcolor`, multi-profile `sweep`, maupun `enhanced::surfaces`).
   - Memicu beberapa bug langsung (wajah kosong karena `bake_materials()` tidak dipanggil otomatis, mata 3D terkubur di dalam kepala, `face_look` nganggur, `crown_ring_nodes` tidak di-compile, dan clipping bahu).

---

## 2. Pemetaan 3 Jalur Paralel yang Harus Disatukan

Saat ini ada tiga jalur konstruksi/render karakter yang tumpang tindih di codebase:

| Jalur | Lokasi Kode | Kondisi Saat Ini | Keputusan Arsitektur |
|---|---|---|---|
| **1. Jalur Universal (Target Tunggal)** | `UnifiedScene::from_construction_ir()` (`core/aetheria-engine/src/studio/unified_scene.rs`) + `planner.rs` + `grammar.rs` | Mendukung objek apa pun via `ConstructionIr` / `Forma-Pipe` + `Material-Lang` + `Rig-Lang` + `Motion-Lang`, tetapi conditioning Hullyeah & bake TextureCraft masih opt-in dan Loverocks SDF/sculpt + `vcolor` + `enhanced::surfaces` belum diekspos penuh ke `ConstructionIr`. | **Jadikan satu-satunya jalur resmi untuk semua objek (termasuk karakter).** |
| **2. Jalur Khusus `CharacterSpecIr` (Bottleneck)** | `core/aetheria-engine/src/studio/universal_construction/character_spec.rs` (`2.169` baris) + `UnifiedScene::from_character_spec()` (`unified_scene.rs:404-416`) | Menerjemahkan kata kunci prompt via `if lower.contains(...)` menjadi ~15 part elips tetap dengan `modifiers: vec![]`. Membatasi ekspresi bentuk dan memaksa tambal-sulam Rust untuk setiap detail baru. | **Hapus sebagai jalur produksi/authoring** (pensiunkan ke jalur Universal murni; jika butuh fixture test deterministik, gunakan dokumen `ConstructionIr` / `Forma-Pipe` biasa). |
| **3. Jalur Legacy 22-Bone Anime** | `core/aetheria-engine/src/studio/character_preview.rs` (`forma_auto_rig_scene`) + `core/aetheria-render/src/unified_anime_base.rs` | Menyimpan logika conditioning bagus (`repair + Catmull-Clark subsurf + cotangent fairing` di `character_preview.rs:143-178`) dan morph kepala/planar UV, tetapi terpisah dari `UnifiedScene` dan terkunci ke skeleton 22-bone tetap. | **Migrasikan logika conditioning/fairing & planar anchor generik ke `UnifiedScene` / `Forma` / `Material Core`, lalu pensiunkan jalur legacy.** |

---

## 3. Audit Koneksi 8 Engine Upstream ke `UnifiedScene`

| # | Engine / Upstream | Lokasi Integrasi | Status Koneksi | Bukti & Celah Konkret |
|---|---|---|---|---|
| 1 | **Forma / Sculta** (`badf9ba`) | `core/forma-{core,lang,print,wasm}`, `planner.rs` | **Terhubung Aktif (Pemakaian ~15%)** | `planner.rs` mengeksekusi Forma-Pipe di `KernelProfile::Enhanced`, tetapi `character_spec.rs:1249` mengirim `modifiers: vec![]` pada 100% komponen. Fitur `subsurf`, `deform`, `solidify`, `bevel`, `boolean`, `remesh`, multi-profile `sweep`, `enhanced::surfaces`, dan Sculta `vcolor`/`pivot` tidak dipakai. |
| 2 | **Hullyeah** (`5813da5`) | `core/hullyeah-core`, `core/aetheria-render/src/parametric/hullyeah_bridge.rs`, `unified_scene.rs:1218` | **Terhubung — OPT-IN (Pasif)** | Mendukung `repair`, `isotropic_remesh`, `voxel_remesh`, `quadrify`, `convex_hulls`, `simplify_planar` lewat `condition_part_with_hullyeah()`, tetapi **tidak jalan otomatis** pada `from_construction_ir()` / `from_character_spec()` (hanya aktif jika caller mengirim `condition_ops`). Conditioning fairing di `character_preview.rs:143-178` juga belum masuk `UnifiedScene`. |
| 3 | **Loverocks** (`2b0d00c`) | `core/forma-core/src/enhanced/sdf.rs`, `core/forma-core/src/deform.rs` | **TERPUTUS dari Pembuat Objek** | `extract_sdf_field`, `sdf_boolean_blend`, dan `SculptMode::{Inflate, Grab, Pinch, Flatten, Crease, Smooth}` + Perlin/Worley noise memiliki **0 pemakai** di seluruh `core/aetheria-engine/src/studio/universal_construction/` dan `unified_scene.rs` (hanya 1 baris di legacy `unified_anime_base.rs:273`). |
| 4 | **TextureCraft** (`cdc6386`) | `core/material-core`, `core/aetheria-engine/src/studio/forma_texture_painter.rs`, `unified_scene.rs:1757` | **Terhubung — OPT-IN (Pasif)** | `bake_part_with_material_system()` + `bake_mesh_maps()` (raytraced AO, thickness, bent normal) sudah terhubung ke `UnifiedScene::bake_materials()`, tetapi **tidak dipanggil otomatis** setelah `set_material_doc()`, dan `self.face_look` (`unified_scene.rs:452`) tidak pernah dibaca baker maupun renderer. |
| 5 | **BoneDry** (`2824f3b`) | `core/bonedry-{core,bind,lint,solve}`, `core/rig-core/src/bonedry_bridge.rs` | **Terhubung Penuh** | Analytic 2-bone IK, cone-limited FABRIK, polyhedral inertia, GVB, dan `scene.lint_rig_hygiene()` (`unified_scene.rs:1683`) aktif end-to-end. |
| 6 | **JoltPhysics + XPBD** (`33df8bc`) | `core/motion-core/src/{jolt_physics,xpbd_softbody}.rs`, `unified_scene.rs:1305-1476` | **Terhubung Penuh** | Ground physics, `enable_jolt_ragdoll()`, dan `attach_cloth_entity()` aktif di `UnifiedScene` dan HTTP bridge. |
| 7 | **Jolteon** (`b8679b9`) | `core/jolteon-{ir,cpu,bvh}`, `core/aetheria-render/src/jolteon_bridge.rs`, `unified_scene.rs:2122` | **Terhubung sebagai Backend Render** | `RenderBackend::JolteonCpu` (offline CPU path-trace/OpenPBR + visual oracle) aktif sejajar dengan `AetheriaWgpu` (`NprV2`/`NprV3`). |
| 8 | **tinyNeDO** (`2299e4c`) | `apps/src/lib/physics/tinyNedo/`, `tinyNedoAdapter.ts`, `unifiedSceneClient.ts` | **Terhubung (Opsional WebGPU Cloth)** | Dipakai client browser untuk simulasi kain WebGPU dengan fallback deterministik ke XPBD CPU. |

---

## 4. Daftar Bug Langsung & Celah Kualitas yang Ditemukan di Kode

Semua temuan berikut diverifikasi langsung dari source code dan perbandingan visual hasil render vs referensi:

1. **Tekstur Wajah & Kain Tidak Ter-bake Otomatis (`unified_scene.rs:404-416`, `L2235-L2243`):**
   - `from_character_spec()` memanggil `scene.set_material_doc(&compiled.material_doc)?`, tetapi tidak memanggil `scene.bake_materials()`.
   - Saat `self.baked_materials` kosong, `render_frame_rgba()` jatuh ke warna solid `part.base_color` tanpa albedo wajah (`anchored_visage_stylized`), tanpa normal map, tanpa AO, dan tanpa bordir kain (`woven_bordered`).
2. **`self.face_look` Tidak Terhubung ke Baker (`unified_scene.rs:222, 451-453`):**
   - `apply_resolved_style_pack()` menyimpan `self.face_look = Some(fs.to_face_look())`, namun field tersebut tidak pernah dibaca di `bake_materials()` maupun `render_frame_rgba()`.
3. **Bola Mata 3D Terkubur di Dalam Kepala (`character_spec.rs:1593`):**
   - `eye_y = y_head - head_ry * 0.62`, sedangkan permukaan depan kepala pada loft `head` berada di `y_head - head_ry * 0.98`. Kedua bola mata 3D tenggelam 36% di dalam tengkorak.
4. **Mahkota Bunga / Ornamen Cincin Kepala Tidak Di-compile (`character_spec.rs:879-888`):**
   - Parser mengisi `hair.crown_ring_nodes = 7` dan `palette.accent_nodes` (5 warna bunga), tetapi `compile_biped_spec()` tidak pernah membaca field tersebut untuk menghasilkan part geometri.
5. **Clipping Bahu & Lengan (`character_spec.rs:1484-1512`):**
   - `sleeve_layer` berupa tabung tunggal yang menembus mesh `arm` dan `shirt` di area pangkal bahu sehingga menimbulkan artefak garis/ink patah.
6. **Geometri Blockout Terlalu Primitif (`character_spec.rs:1249-1820`):**
   - `modifiers: vec![]` pada seluruh komponen.
   - Rambut hanya 1 loft helm + 5 kerucut poni mengambang + 2 tabung lurus (belum memakai helai pita berlapis / *side-locks* / kepang bersegmen nyata).
   - Tangan hanya 1 sweep oval tanpa ibu jari & jari; sepatu bot hanya 1 loft tumpul tanpa sol/lidah/tali; sabuk polos tanpa gesper; aksesori `hip_pack` hanya `PrimitiveKind::Sphere` tanpa tali selempang.
   - Hasil akhir mengalami fenomena *low-detail blockout in -> clean cel-shaded mannequin out* meskipun renderer NprV2/V3, BoneDry, Hullyeah, dan TextureCraft sudah tersedia di hilir.

---

## 5. Roadmap Perbaikan (Satu Jalur Universal + Aktivasi Penuh 8 Engine)

Urutan eksekusi yang disarankan (1 batch = 1 fokus terverifikasi, tanpa menambah kernel baru dan tanpa hardcode karakter):

### Batch 1 — Aktifkan Pipeline Universal Otomatis di `UnifiedScene` & Perbaiki Bug Kritis
- Pastikan `UnifiedScene` menjalankan tahap pasca-konstruksi secara konsisten untuk **semua objek** (bukan hanya karakter):
  - Opsi conditioning default yang bersih (repair topologi + optional Hullyeah/fairing untuk mesh organik tanpa merusak sudut tajam mekanikal).
  - Auto-bake `MaterialSystem` saat `material_doc` disetel dan siap dirender (atau validasi eksplisit sebelum render agar tidak diam-diam jatuh ke warna datar tanpa tekstur).
  - Sambungkan `self.face_look` / parameter `StylePack` ke overrides `bake_part_with_material_system()` agar gaya visual (storybook, anime, semi-realistic) benar-benar memengaruhi tekstur yang di-bake.
- Perbaiki bug langsung pada anchor wajah, posisi mata, dan clipping bahu bila masih ada fixture yang memakainya selama masa transisi.

### Batch 2 — Ekspos Penuh Kemampuan Forma/Sculta & Loverocks ke `ConstructionIr` / `planner.rs`
- Perluas `GeometryIntent` & `ModifierOp` di `core/aetheria-engine/src/studio/universal_construction/{ir,grammar,planner}.rs` agar 100% generik dan mengekspos kemampuan kernel yang sudah ada:
  - **Loverocks SDF & Sculpt:** `sdf_boolean_blend`, `extract_sdf_field`, serta `deform("inflate" | "grab" | "pinch" | "flatten" | "crease" | "smooth" | "noise", ...)`.
  - **Forma Enhanced Surfaces:** `dynamic_ribbon` (pita, helai rambut, tali, kerah), `conformal_patch` (ornamen menempel permukaan), `tapered_capsule`, dan `open_sheet` dengan ketebalan (`solidify`).
  - **Sculta `badf9ba` Features:** `vcolor` / `bake_color` (`COLOR_0`), `pivot(...)`, bare `smooth(angle)`/`flat()`, dan `union([...])`.
  - **Hullyeah Conditioning Stage dalam `ConstructionIr`:** Izinkan komponen atau scene mendeklarasikan tahap conditioning (`repair`, `fair`, `isotropic_remesh`, `quadrify`, `simplify_planar`) sebagai bagian standar dari rencana konstruksi.

### Batch 3 — Hapus Jalur Khusus Karakter & Satukan ke 1 Jalur Universal
- Pensiunkan jalur khusus `character_spec.rs` / `UnifiedScene::from_character_spec()` serta jalur legacy `character_preview.rs` / `unified_anime_base.rs` setelah seluruh fitur generiknya (conditioning, planar/anchored UV, GVB arbitrary rigging) hidup sepenuhnya di `UnifiedScene::from_construction_ir()` + `Forma-Pipe` + `Material-Lang` + `Rig-Lang`.
- Authoring objek kompleks (termasuk karakter, busana berlapis, rambut, aksesori, prop, lingkungan) dilakukan melalui **komposisi Universal** (AI/planner/user menyusun `ConstructionIr` / `Forma-Pipe` + `Material-Lang` + `Rig-Lang` secara bebas), bukan lewat parser `if lower.contains(...)` khusus karakter di Rust.

### Batch 4 — Verifikasi Kualitas End-to-End pada 1 Jalur Universal
- Bangun uji kualitas lintas domain (karakter organik berlapis, prop/aksesori detail, objek mekanikal) **100% melalui jalur Universal tunggal** (`ConstructionIr` / `Forma-Pipe` -> Forma + Loverocks -> Hullyeah -> TextureCraft -> BoneDry -> Jolt -> `AetheriaWgpu` NprV3 & `JolteonCpu`).
- Validasi tidak ada regresi topologi (`watertight`, `non_manifold_edges == 0`), rigging hygiene (`bonedry-lint` 0 error), tekstur ter-bake penuh (0 silent flat fallback), dan verifikasi visual langsung.

---

## 6. Pembersihan Dokumen Usang di `docs/`

Tiga laporan historis sync Forma `v0.4.6` (`48d3a98`) yang sudah digantikan oleh sync `wrong-nebula/sculta@badf9ba` (`docs/AETHERIA-CURRENT-STATE-AUDIT.md`, `docs/FORMA-UPSTREAM-SYNC-REPORT.md`, dan `docs/AETHERIA-POST-SYNC-STATUS.md`) telah **dihapus** (tercatat di riwayat git bila diperlukan kembali).

Seluruh 8 kontrak arsitektur kanonik dan dokumen pendukung tersisa di `docs/` terverifikasi bebas broken link.
