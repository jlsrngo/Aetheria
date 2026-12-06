# Aturan & Arah Pengerjaan Aetheria Rig (WAJIB)

Dokumen ini adalah pedoman permanen untuk pengembangan kernel rigging **Aetheria Rig** (`core/rig-core`, `core/rig-lang`, `grammar/aetheria_rig.gbnf`) sebagai pasangan simetris dari **Forma** (`core/forma-core` + `core/forma-lang`) dan **Motion** (`core/motion-core` + `core/motion-lang`).

---

## 1. Arsitektur 3 Kernel Simetris (Pure CPU, Deterministik, WASM-Safe)

AetheriaNexus memisahkan tiga domain matematika inti menjadi tiga pasangan kernel + bahasa komposisional yang seragam:

| Domain | Kernel Matematika | Bahasa & Evaluator Transaksional | Grammar Formal (LLM) |
|---|---|---|---|
| **Geometri 3D** | `core/forma-core` | `core/forma-lang` | `grammar/forma_pipe.gbnf` |
| **Rigging & Skinning** | `core/rig-core` | `core/rig-lang` | `grammar/aetheria_rig.gbnf` |
| **Motion & Fisika** | `core/motion-core` | `core/motion-lang` | `grammar/aetheria_motion.gbnf` |

> **`core/aetheria-render`** tetap berperan sebagai **GPU Character Renderer (`wgpu`/WGSL) & glTF/VRM Runtime**. Semua matematika rigging generik (arbitrary skeleton DAG, joint limits, IK/Aim/CopyRot/Driver, skin binding & DQS/LBS) wajib hidup di `core/rig-core` (pure CPU, tanpa dependensi GPU/`wgpu`).

---

## 2. Prinsip Utama Aetheria Rig

1. **Bebas dari lock-in Humanoid Preset.**
   - `RigSkeleton` adalah DAG tulang *arbitrary* (`BTreeMap<String, RigBone>`), bukan enum 22 tulang humanoid.
   - LLM harus dapat menyusun rig untuk **manusia, hewan berkaki empat, naga bersayap & berekor, laba-laba 8 kaki, kendaraan (roda + kemudi + pintu), mech, maupun prop mekanis** menggunakan operasi komposisional yang sama.
2. **Bahasa Rig-Pipe & Grammar GBNF (`grammar/aetheria_rig.gbnf`).**
   - Komunikasi LLM → Rig menggunakan perintah komposisional terstruktur: `bone`, `chain`, `mirror`, `limit`, `ik`, `aim`, `copy_rot`, `ctrl`, `driver`, `pose`, `bind_rigid`, `bind_auto`.
   - Eksekusi melalui `rig-lang::eval_rig_script` / `eval_rig_script_with_meshes` bersifat **transaksional penuh**: jika parsing, validasi nama tulang, atau validasi DAG (cycle / missing parent) gagal, seluruh `RigSystem` di-*rollback* tanpa menyisakan state rusak.
3. **Integrasi Langsung ke `forma-core::PolyMesh` & Volume-Preserving Skinning.**
   - `bind_forma_mesh_rigid` (prop, roda, pintu, helm) dan `bind_forma_mesh_auto` (top-4 inverse-distance normalized weights) langsung mengikat mesh hasil Forma ke skeleton sembarang.
   - Mendukung **Dual Quaternion Skinning (DQS)** dengan *antipodal hemisphere check* agar volume sendi terjaga (menghindari *candy-wrapper collapse*), serta **Linear Blend Skinning (LBS)**.
4. **Deterministik & Pure CPU.**
   - Menggunakan `BTreeMap` / `BTreeSet` (tanpa urutan acak `HashMap`, tanpa RNG).
   - Tetap pure CPU agar kompilasi & pengujian cepat serta siap dikompilasi ke WASM bila diperlukan.

---

## 3. Batas Tanggung Jawab (Dilarang Dicampur)

- **Forma (`forma-core`/`forma-lang`)**: membangun & memodifikasi geometri 3D (`PolyMesh`). Tidak menghitung tulang, IK, atau skinning.
- **Rig (`rig-core`/`rig-lang`)**: membangun topologi tulang *arbitrary*, *joint limits*, *constraints/drivers*, *IK/Aim*, dan *mesh-to-skeleton skinning* (DQS/LBS). Tidak menghitung simulasi fisika dunia atau timeline film.
- **Motion (`motion-core`/`motion-lang`)**: menghitung trajektori, simulasi fisika (rigid body, collision, cloth), dan evaluasi pose seiring waktu.
- **Renderer (`aetheria-render`, WebGPU/HTML5 stage)**: hanya me-render hasil evaluasi, bukan sumber kebenaran matematika rig atau fisika.

---

## 4. Kriteria Verifikasi Wajib

Setiap perubahan pada `core/rig-core`, `core/rig-lang`, atau `grammar/aetheria_rig.gbnf` wajib lulus seluruh benchmark 6 kategori di `core/rig-lang/tests/rig_kernel_benchmarks.rs`:

1. Humanoid (`bone` + `mirror` + `limit` + FABRIK `ik` convergence).
2. Quadruped Dragon (spine, 4 kaki, sayap cermin, rantai ekor 5-segmen, `ctrl` + `driver` flap & rahang).
3. 4-Wheel Vehicle (chassis, 4 roda, `steer` driver, pintu berengsel dengan clamping `limit`).
4. 8-Legged Spider (thorax + 4×2 rantai kaki cermin + IK foot target).
5. Direct Forma `PolyMesh` (`bind_auto` + `bind_rigid` + DQS vs LBS volume preservation pada tekukan 90°).
6. Transactional Rollback, Cycle Rejection, dan kelengkapan operasi di `grammar/aetheria_rig.gbnf`.
