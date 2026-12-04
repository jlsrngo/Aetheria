# Audit Paritas Fisika Aetheria vs Blender (2026-12-04)

Status: **Selesai sebagian** — audit selesai, paritas belum penuh.
Sifat: read-only terhadap kode. Tidak ada perubahan pada `core/`, `Cargo.toml`, atau aset pengguna.

## 1. Ruang Lingkup & Metode

- Aetheria: working tree saat ini, HEAD `fd7d5a84de313fb1778b2eef29326f7c802d2628` (2026-12-04), termasuk perubahan belum-commit pada `rigid_body.rs`, `soft_body.rs`, `scene_physics.rs`, `physics_intent.rs`, `physics_bridge.rs`.
- Blender: source resmi pada revisi yang dikutip dokumen proyek, `18206591495d0e112be17e3b903a6009df9da232`.
- Berkas Blender yang dibaca:
  - `intern/rigidbody/rb_bullet_api.cpp`
  - `source/blender/blenkernel/intern/rigidbody.cc`
  - `source/blender/blenkernel/intern/cloth.cc`
  - `source/blender/blenkernel/intern/softbody.cc`
  - `source/blender/simulation/intern/implicit_blender.cc`
  - `source/blender/simulation/SIM_mass_spring.h`
  - `source/blender/makesdna/DNA_cloth_types.h`
  - `source/blender/makesdna/DNA_rigidbody_types.h`
  - `source/blender/makesrna/intern/rna_cloth.cc`, `rna_rigidbody.cc`
- Klaim dokumen internal diperlakukan sebagai hipotesis dan dicek ke kode.
- Tidak menjalankan `cargo`/tes karena ada build proses lain dan instruksi menjaga cache build. Verifikasi di sini **statis** (baca kode + source Blender), bukan hasil eksekusi.

## 2. Putusan Ringkas

Paritas bersifat **behavioral, bukan identitas algoritma**:

| Domain | Blender | Aetheria | Paritas |
|---|---|---|---|
| Rigid body | Bullet: `btSequentialImpulseConstraintSolver`, 10 substep/frame, 10 iterasi | Rapier 3D 0.36, fixed `1/240 s`, iterasi solver tidak disetel | **Sedang** |
| Cloth | Implicit mass-spring + conjugate gradient, `stepsPerFrame=5`, model lengkap (pressure, sewing, tearing, shrink, internal spring, angular bending) | PBD default, XPBD opt-in, 4 substep × 8 iterasi, tanpa pressure/sewing/tearing/shrink/internal spring | **Rendah–Sedang** |
| Soft body | Implicit mass-spring, goal + edge/bend spring, volume/aero, collision cache | XPBD, goal + edge stretch + volume; bending **tidak ada** walau parameter ada | **Rendah–Sedang** |
| Secondary motion (scarf/cape/hair) | Tidak ada padanan langsung (cloth/particle/hair) | Verlet chain, VRM spring, angular spring; preset hero hardcoded | **Tidak sebanding** |
| Kopling tabrakan | Cloth/soft collide dengan mesh collision object arbitrer | Proxy sphere/box/capsule/plane/compound; `ConvexHull` & `TriMesh` **dilewati diam-diam** | **Sedang, ada lubang** |
| Cache/scrub | Point cache disk, progress/cancel, invalidasi | Bake LRU in-memory 32 entri/16 MB, scrub O(1), tanpa progress/cancel/disk | **Sedang** |
| "Unified sim core" | — | `SimScheduler`/`SimStatus`/`SimExecutionMode` tidak dipakai loop nyata | **Rendah** |

Kesimpulan: untuk gerak karakter stylized, Aetheria cukup mampu. Untuk klaim "setara Blender" pada cloth/soft-body, **belum**. Rigid body paling dekat, tetapi parameter solver belum disamakan.

## 3. Ground Truth Blender (angka & perilaku)

### 3.1 Rigid body (Bullet)

- `rigidbody.cc:1156-1159`: default `substeps_per_frame = 10`, `num_solver_iterations = 10` ("10 is bullet default"); komentar menyebut frame internal 240 Hz (24 fps × 10).
- `rigidbody.cc:2263-2279`: `timestep = 1/fps × frame_diff × time_scale`; `substep = timestep / substeps_per_frame`; tiap substep memanggil `RB_dworld_step_simulation(world, substep, 0, substep)` — fixed step, bukan interpolasi internal.
- `rb_bullet_api.cpp:140`: `btSequentialImpulseConstraintSolver`.
- `rb_bullet_api.cpp:179-193`: `info.m_numIterations = num_solver_iterations`; ada opsi split impulse.
- `DNA_rigidbody_types.h:209-211`: field default 0; nilai runtime diisi 10 oleh `rigidbody.cc`.

### 3.2 Cloth

- `DNA_cloth_types.h:82`: `Cvi = 1.0` (viscous/fluid damping).
- `:88`: `mass = 0.3` untuk **seluruh cloth**.
- `:92`: `shear = 5.0`; `:94`: `bending = 0.5`; `:96`: `max_bend = 0.5`; `:100`: `max_shear = 5.0`.
- `:106-108`: `timescale = 1.0`, `time_scale = 1.0`.
- `:116-117`: `defgoal = 0.0`, `goalspring = 1.0`.
- `:158`: `bending_damping = 0.5`.
- `:163`: `stepsPerFrame = 5`; `:169`: `maxspringlen = 10` (persen); `:171`: `solver_type = 0`.
- `:188`: `bending_model = CLOTH_BENDING_ANGULAR` (default angular, bukan linear).
- `:191-200`: `tension = compression = 15.0`; `tension_damp = compression_damp = shear_damp = 5.0`.
- `:209-212`: internal tension/compression = 15.0.
- `:222-228`: self-collision `epsilon = 0.015`, `self_friction = 5.0`, `friction = 5.0`, `damping = 0.0`.
- `cloth.cc:252`: `dt = 1 / stepsPerFrame`.
- `implicit_blender.cc:946-1010`: conjugate gradient, `conjgrad_looplimit = 100`, epsilon 1e-4; solver implisit, bukan PBD/XPBD.

### 3.3 Soft body

- `softbody.cc:120`: `SOFTGOALSNAP = 0.999`; goal ≥ 0.999 diperlakukan sebagai ikatan penuh.
- `:837-852`: goal dari `OB_SB_GOAL`, `defgoal`; `bp->mass = 1.0`; `bp->choke = 0`.
- `:1410-1439`: collision choke/aero edge.
- Solver memakai mass-spring implisit (CG) yang sama dengan `implicit_blender.cc`, bukan XPBD.

## 4. Ground Truth Aetheria (angka & perilaku)

### 4.1 Rigid body

- `rigid_body.rs:25`: `DEFAULT_FIXED_DT = 1/240`.
- `:27-28`: maksimum 512 body, 512 joint, durasi 120 s.
- `:55-85`: `PhysicsShapeSpec` kini mencakup `ConvexHull`, `TriMesh`, `Compound` (dokumen lama bilang tidak ada).
- `:629-630`: `IntegrationParameters::default(); integration_parameters.dt = scene.fixed_dt;` — **iterasi solver tidak disetel**, jadi memakai default Rapier, bukan 10.
- `:841`: `force_field` dipakai (gravity/wind/gust).
- `:1000-1047`: shape builder mendukung `trimesh` dan `compound`.
- `:1105-1178`: `extract_sim_colliders` memetakan Sphere/Box/Capsule/Plane/Compound. Baris `:1178` secara eksplisit `PhysicsShapeSpec::ConvexHull { .. } | PhysicsShapeSpec::TriMesh { .. } => {}` — **dilewati tanpa error**.

### 4.2 Cloth

- `cloth_sim.rs:14`: maksimum 4096 partikel.
- Default (`:72-127`): gravity `-9.81`, gust `1.25 Hz`, damping `0.02`, stiffness `0.95`, `fixed_dt = 1/120`, substeps `4`, iterations `8`, thickness `0.012`, self-collision off, radius `0.02`, `xpbd_compliance = None`, dihedral bend off.
- `:683-730`: jika `xpbd_compliance = None` (default) → PBD stiffness `0.95`; jika `Some` → XPBD Lagrange (`alpha_tilde = alpha / sub_dt²`).
- `:732-741`: dihedral bending hanya jika `enable_dihedral_bend`.
- `:753-822`: self-collision particle via spatial hash (opsional).
- Tidak ada: pressure/volume, sewing, tearing, shrink, internal springs, linear bending model, spring max length.

### 4.3 Soft body

- `soft_body.rs:1-5`: doc mengklaim "cross-brace/dihedral bending".
- `:28-29`: `bend_compliance` ada; `:60-62`: default `0.005`.
- `:385-...` solver hanya: edge stretch, weighted goal, volume (jika `preserve_volume`), collider/floor. **`bend_compliance` tidak pernah dipakai** — parameter mati.
- Default: goal `0.002`, stretch `0.0005`, bend `0.005` (mati), volume `0.0002`, damping `0.03`, `1/120`, substeps `4`, iterations `8`, thickness `0.01`, volume preservation on.

### 4.4 Secondary motion (khusus Aetheria)

- `physics.rs:10`: `GRAVITY_M_S2 = 9.81`.
- `:40-41`: anticipation `0.20`, land `0.78`; `:47`: crouch `-0.145 × scale`; `:58`: `air_dur` clamp `0.32..0.72`; `:65`: apex `0.44 × scale`; `:78`: knee tuck `0.14 × scale`; `:93`: landing dip `-0.175 × scale`.
- `:127-152`: preset `hero_scarf` (7 node, gust `1.85 Hz`, amp `2.6`) dan `hero_cape` (5 node, gust `1.35 Hz`, amp `1.2`).
- `:169-171`: fps clamp `12..60`, lookback `18` frame, substeps `4`; `:226`: 3 iterasi constraint.
- `vrm_spring.rs:305`: auto-expand chain memakai `0.85, 0.42, Vec3::NEG_Y, 0.38, 0.02` hardcoded.
- `angular_spring.rs:14-16`: 4 substep, lookback 14 frame; `:22`: frekuensi `0.8..6.5 Hz`.
- `spring.rs:18-33`: default `150/14/1.0/0.055/-0.004`; bowtie `220/16/0.8/0.025/-0.002`.

### 4.5 Shared core & cache

- `sim_core.rs:11-57`: `SimScheduler`, `SimStatus`, `SimExecutionMode`; **hanya direferensikan di `sim_core.rs` sendiri (tes)**, tidak dipakai `rigid_body`/`cloth_sim`/`soft_body`.
- `sim_core.rs:61-90`: `SimForceField` dipakai `rigid_body.rs:841` dan `physics_intent.rs:359`.
- `sim_core.rs:96-115`: proxy hanya Sphere/Capsule/Box/Plane.
- `bake.rs:16-17`: cache 32 entri / 16 MB; LRU deterministik; key mencakup solver version.
- `physics_bridge.rs`: endpoint HTTP bake/intent; tidak mengekspos cloth/soft-body secara langsung.

## 5. Daftar Hardcode Aetheria-Specific

| Lokasi | Nilai | Catatan |
|---|---|---|
| `physics.rs:40-41` | `0.20`, `0.78` | timing lompat karakter |
| `physics.rs:47,76,93` | `-0.145`, `-0.175` | crouch/dip × scale |
| `physics.rs:58` | `0.32..0.72` | durasi udara |
| `physics.rs:65` | `0.44 × scale` | apex |
| `physics.rs:78` | `0.14 × scale` | knee tuck |
| `physics.rs:86` | koefisien torso lean | `0.24/-0.08/0.16` |
| `physics.rs:127-152` | scarf/cape preset | node, gust, damping, wind |
| `physics.rs:169-171,226` | `12..60 fps`, `18`, `4`, `3` | lookback/substep/iterasi |
| `vrm_spring.rs:305` | `0.85/0.42/0.38/0.02` | auto-expand chain |
| `angular_spring.rs:14-16,22` | `4/14/0.8..6.5` | substep/lookback/frekuensi |
| `spring.rs:18-33` | `150/14/...` | default spring |
| `cloth_sim.rs:72-127` | `0.95/0.02/0.012/120Hz/4/8` | default cloth |
| `soft_body.rs:54-89` | `0.002/0.0005/0.005/0.0002/0.03` | default soft body |
| `rigid_body.rs:25-28` | `1/240`, `512`, `512`, `120` | batas solver |
| `bake.rs:16-17` | `32`, `16 MB` | batas cache |

Implikasi: engine generik masih membawa preset satu hero ("Aria") dan asumsi chibi/anime. Ini bukan paritas Blender, melainkan tuning produksi yang bocor ke engine.

## 6. Gap & Risiko Konkret

### P0 — korupsi perilaku / API menyesatkan

1. **Collider `ConvexHull` & `TriMesh` dilewati diam-diam** (`rigid_body.rs:1178`). Cloth/soft-body tidak akan bertabrakan dengan body ber-shape itu, tanpa error. Pengguna melihat "tembus" dan tidak tahu sebabnya.
2. **`soft_body::bend_compliance` mati** (`soft_body.rs:28-29,60-62`; tidak dipakai di `385+`). Doc modul menjanjikan dihedral bending; kode tidak punya constraint bending sama sekali. Ini bug dokumentasi + fitur palsu.
3. **Iterasi solver Rapier tidak disamakan** (`rigid_body.rs:629-630`). Blender 10 iterasi; Aetheria memakai default Rapier. Tumpukan body/joint dan kontak akan terasa berbeda (lebih lembek/lebih kaku) meski dt sama.

### P1 — arsitektur & paritas

4. **`SimScheduler`/`SimStatus`/`SimExecutionMode` tidak terpasang** di loop nyata. "Unified simulation core" masih tipe + tes, bukan orkestrasi.
5. **Cloth kehilangan model Blender**: pressure/volume, sewing, tearing, shrink, internal springs, linear bending, `maxspringlen`. XPBD pun opt-in, default PBD. Untuk drape sederhana cukup; untuk kain tertutup/tebal/robek, tidak.
6. **Soft body bukan mass-spring implisit**; XPBD dengan goal/volume. Perilaku gesit dan stabil, tetapi respons frekuensi/redaman berbeda dari Blender.
7. **Cache tidak punya progress/cancel/persistensi disk**; Blender point cache punya. Scrub O(1) sudah baik, tetapi bake panjang tak bisa dibatalkan/dipantau.

### P2 — pemeliharaan

8. **Dokumen basi**:
   - `docs/physics/BLENDER_REFERENCE_AUDIT.md:24-25` bilang `TriMesh`/`Compound` tidak ada — sekarang ada.
   - `:80-84` bilang tidak ada soft-body solver — sekarang ada (walau bending mati).
   - `docs/physics/PHYSICS_IMPLEMENTATION_ROADMAP.md` klaim Fase 0–6 selesai + tes lulus. Kode mendukung sebagian besar, tetapi klaim "Phase 5: `scene.rs`" perlu dicek ulang; wiring ada di `scene.rs:77-78`, bukan `scene_physics.rs` saja.
9. **Tidak ada tes untuk dead parameter / silent skip**. `physics_gate.rs` punya 6 tes bagus (free fall, restitution, contact, resting, joint, determinism), tetapi tidak menangkap `ConvexHull`/`TriMesh` skip atau `bend_compliance`.
10. **Test inline**: `cloth_sim` 7, `soft_body` 3, `sim_core` 3, `bake` 3, `physics_intent` 3, `scene_physics` 2, `physics` 2, `rigid_body` 0 (ditutup `physics_gate.rs`). Klaim roadmap "3/3 soft_body" konsisten; "7/7 cloth" konsisten.

## 7. Rekomendasi Berurutan

1. **Perbaiki proxy collider** (P0): untuk `ConvexHull`, kirim AABB/hull vertices sebagai proxy; untuk `TriMesh`, kirim AABB atau triangle soup. Jika sengaja tidak didukung, kembalikan `[PERIKSA]`/warning, jangan `=> {}`.
2. **Hapus atau implementasikan `bend_compliance`** (P0). Opsi murah: hapus dari spec + doc. Opsi benar: tambah constraint dihedral seperti cloth.
3. **Ekspos `num_solver_iterations`** (P0/P1): set default 10 agar sebanding Bullet; dokumentasikan `num_additional_friction_iterations`, `max_ccd_substeps`.
4. **Pasang atau hapus `SimScheduler`** (P1). Jika dipertahankan, jadikan satu loop yang benar-benar memanggil rigid/cloth/soft dengan urutan tetap.
5. **Pindahkan preset hero** (`hero_scarf`, `hero_cape`, timing lompat) ke data/preset di luar engine (P1), sisakan default generik.
6. **Perbarui dua dokumen fisika** agar cocok HEAD (P1).
7. **Tambahkan tes regresi** (P1): semua varian `PhysicsShapeSpec` menghasilkan proxy atau error eksplisit; soft-body bend benar-benar mengubah bentuk; iterasi solver terbaca dari spec.
8. **Fitur cloth Blender** (P2) hanya jika produk butuh: pressure/volume, sewing, tearing, shrink, internal springs.

## 8. Verifikasi

- Dilakukan: pembacaan source Blender pada revisi `1820659…`; pembacaan kode Aetheria; grep konstanta & pemakaian; cek wiring `scene.rs`; cek nama tes `physics_gate.rs`.
- Tidak dilakukan: `cargo test`, `cargo check`, benchmark, atau menjalankan aplikasi — karena ada proses build lain dan cache build harus dijaga.
- Karena itu, klaim "tes lulus" di roadmap **tidak diverifikasi ulang** di audit ini; hanya strukturnya yang dicek.

## 9. Temuan di Luar Scope

- `docs/physics/BLENDER_REFERENCE_AUDIT.md` sudah usang dan menyesatkan; perlu revisi terpisah.
- Preset hero/chibi di engine melanggar prinsip engine generik; perlu keputusan produk, bukan sekadar patch fisika.
