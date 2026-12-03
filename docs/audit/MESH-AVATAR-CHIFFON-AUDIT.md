# Mesh Avatar Studio & Chiffon Deep Source Audit (`mesh-avatar-chiffon` Fase 0–1)

> **Tanggal Audit:** 2026-12-04 | **Rujukan:** `docs/references/mesh-avatar-chiffon/{01-MESH-AVATAR-STUDIO.md,02-CHIFFON.md,03-AETHERIA-AUDIT-AND-ARCHITECTURE.md}`  
> **Scope Kode:** `core/aetheria-rig/src/{cloth_sim.rs,gltf_cloth.rs,character_cloth.rs,skin25d.rs,vrm_spring.rs}` & `core/aetheria-engine/src/studio/motion_registry.rs`

---

## 1. Aturan Lisensi & Clean-Room Boundary

- Tidak ada port kode C++ Unreal Engine dari `ruyo/Chiffon` ataupun bundler runtime dari `mesh-avatar-studio`.
- Seluruh implementasi di Aetheria dibangun clean-room murni di Rust (`aetheria-rig`) memakai `glam`, `tiny-skia`, `wgpu`, dan data layout Aetheria.

---

## 2. Matriks Pemetaan Konsep Referensi -> Implementasi Aetheria Aktual

| Konsep Referensi (`Mesh Avatar Studio` / `Chiffon`) | Status Sebelum Audit | Implementasi Aktual Aetheria | Gap & Tindakan Fase 1 (`T011`) |
| :--- | :--- | :--- | :--- |
| **Dual Quaternion Skinning (DQS)** & anti-candy-wrapper | **Implemented** | `aetheria-rig/src/skin25d.rs` (`DualQuat`, antipodal sign flip, auto weights `MAX_INFLUENCES = 4`, convex polygon clipping) | Terverifikasi (`3` unit tests `skin25d` lulus); terhubung ke `cutout_rig`. |
| **Multi-tier Verlet / Cloth Topology & Colliders** | **ImplementedLimited** | `aetheria-rig/src/cloth_sim.rs` (`ClothMeshSim`: structural, diagonal shear, bend `i+2`, `CapsuleCollider`, floor plane, wind gust, spatial-hash self-collision) | Sebelumnya memakai Gauss-Seidel position relaxation biasa (sensitif terhadap jumlah `substeps`) dan belum punya skinning backstop tether. |
| **True XPBD Compliance (`alpha / dt^2` + `lambda` Lagrange Multiplier)** | **Missing -> Added (`T011`)** | `cloth_sim.rs`: field opsional `xpbd_compliance: Option<f32>` pada `ClothMeshSpec` + per-substep `lambdas` reset | **Tutup gap:** menjaga kekakuan kain invarian terhadap `substeps`/`fixed_dt` tanpa merusak determinisme preset lama. |
| **Skinning Backstop / MaxDistance Tether** | **Missing -> Added (`T011`)** | `cloth_sim.rs`: `ClothMeshSim::apply_skin_backstop_tether` | **Tutup gap:** menambatkan partikel kain bebas ke jangkar skinning animasi dalam radius maks `backstop_radius_m` untuk mencegah kain terlepas jauh saat gerak cepat. |
| **Pose-Driven Anime Fold & VRM SpringBone** | **Implemented** | `gltf_cloth.rs` (`ClothFoldState`), `vrm_spring.rs`, `character_cloth.rs` | Tersedia untuk `.glb`/`.vrm` dan karakter built-in. |
| **GPU Compute Cloth Solver (`ChiffonGpuSolver`)** | **Deferred / Future Phase** | CPU grid sim (`MAX_CLOTH_PARTICLES = 4096`) cukup untuk headless/rig budget saat ini | Dijaga sebagai kandidat masa depan bila jumlah partikel kain per adegan melebihi budget CPU deterministik. |

---

## 3. Verifikasi & Status

- Test `cargo test -p aetheria-rig --lib -- cloth_sim skin25d` memverifikasi:
  - Draping & pinned edge, capsule/floor non-penetration, wind determinisme, DQS volume preservation (`skin25d`).
  - XPBD Lagrange compliance solver + skinning backstop tether constraint (`cloth_sim` baru).
