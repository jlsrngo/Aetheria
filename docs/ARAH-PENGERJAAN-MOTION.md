# Pedoman Permanen Pengembangan Aetheria Motion Kernel

Dokumen ini adalah **sumber kebenaran tunggal dan permanen** untuk pengembangan `core/aetheria-motion`. Setiap agent dan pengembang wajib mematuhinya agar Aetheria Motion tetap berkembang sebagai **Motion & Physics Kernel** sejati — bukan sekadar JSON interpreter atau koleksi fungsi interpolasi.

---

## 1. Tujuan & Filosofi Arsitektur (Selaras dengan Forma)

AetheriaNexus memiliki **dua kernel inti dengan batas tanggung jawab tegas**:
- **Forma (`core/forma-core`, `core/forma-lang`):** kernel konstruksi, topologi, dan komputasi geometri 3D.
- **Aetheria Motion (`core/aetheria-motion`):** kernel konstruksi gerakan, kinematika, dinamika, fisika, constraint, dan simulasi.

Pemetaan arsitektur setara Forma:

| Konsep Forma | Padanan di Aetheria Motion | Modul (`core/aetheria-motion/src/`) |
|---|---|---|
| Geometry Kernel | Motion Kernel & FK/IK Kinematics | `kernel.rs`, `interpolation.rs` |
| Geometry Operations | 16 Canonical Motion Operations | `kernel.rs` (`evaluate_motion_op`) |
| Forma Grammar & Parser | Motion Grammar & Universal JSON Parser | `motion_ir.rs` (`MOTION_GRAMMAR_SPEC`, `parse_universal_doc_to_ir`) |
| Scene / IR | Motion IR & DAG Topological Planner | `motion_ir.rs` (`MotionIrProgram`, `topo_sort_entities`) |
| Geometry Solver | Physics Kernel & Constraint Solver | `physics.rs` (`PhysicsWorld`, `ClothSim`) |
| Execution Pipeline | Simulation World + Fixed-Timestep Bake/Replay | `world.rs` (`SimulationWorld`, `WorldSnapshot`) |
| Geometry Integration | Forma PolyMesh -> Collider & Rigid Body Bridge | `forma_bridge.rs` (`collider_from_forma_mesh`, `rigid_body_from_forma_mesh`) |

---

## 2. Execution Pipeline Resmi

```
UniversalMotionDoc (JSON)
  → Validation (`validate_universal_motion_doc`)
  → Parsing (`parse_universal_doc_to_ir`)
  → Motion IR (`MotionIrProgram`)
  → Semantic Analysis & Hierarchy DAG (`topo_sort_entities`)
  → Kernel Execution (`evaluate_motion_op`, `compose_hierarchy`, `KinematicChain`)
  → Physics Solving (`PhysicsWorld::step`, `ClothSim::step` — fixed timestep)
  → Simulation State (`WorldSnapshot`, `SimulationWorld::bake` / `sample_cached`)
  → Runtime Output (dikonsumsi `aetheria-engine` / `aetheria-rig` / browser renderer)
```

---

## 3. Batasan Tanggung Jawab (Anti-Tumpang Tindih)

1. **Forma ↔ Motion (`forma_bridge.rs`):**
   - Forma hanya membangun & memvalidasi geometri (`PolyMesh`).
   - Aetheria Motion membaca `PolyMesh` untuk membangun `ColliderShape::TriangleMesh` dan menghitung massa/inersia `RigidBodyState` — **tidak pernah** memindahkan operasi geometri ke Motion atau simulasi fisika ke Forma.
2. **Renderer tidak menghitung fisika:**
   - Seluruh kalkulasi kinematika, collision, momentum, joint, spring, dan cloth dijalankan deterministik di CPU dalam `core/aetheria-motion`. Renderer/browser hanya menampilkan `WorldSnapshot`.
3. **Kompatibilitas Universal Motion JSON tetap utuh:**
   - LLM tetap berkomunikasi lewat `UniversalMotionDoc` JSON dan tool-calling yang sudah ada.
   - Dilarang menambah LLM baru, membuat protokol komunikasi paralel, atau merusak schema `UniversalMotionDoc` eksisting.

---

## 4. Aturan Penambahan Fitur & Non-Goals

Setiap penambahan di `core/aetheria-motion` wajib:
- Terintegrasi ke `MotionOpKind` / `MotionIrProgram` / `SimulationWorld` (bukan fungsi yatim di luar pipeline).
- Deterministik (`BTreeMap`, fixed timestep, bebas RNG tak-terkendali).
- Lulus validasi matematis & stabilitas numerik di `core/aetheria-motion/tests/motion_kernel_benchmarks.rs`.

**Non-Goals (Dilarang):**
- Menjadikan `aetheria-motion` sekadar pemroses keyframe/easing tanpa solver.
- Membuat IR kedua, runtime paralel, atau memindahkan solver fisika ke JS/browser.
- Menambahkan dependency besar di luar alasan teknis yang kuat.
