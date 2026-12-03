# Chiffon — Referensi XPBD, Collision, dan Skinning

## PART 2 — SOURCE CODE REFERENCE: CHIFFON



**Repository:**

https://github.com/ruyo/Chiffon



Chiffon merupakan referensi utama untuk implementasi XPBD, GPU simulation, collision, topology cooking, dan skinning integration.



Jangan port kode Unreal Engine secara langsung.



Pelajari algoritma dan data structures-nya, lalu implementasikan ulang menggunakan arsitektur Aetheria.



### 1. CPU XPBD Solver



**File:**

- `Source/Chiffon/Private/ChiffonCpuSolver.cpp`

- `Source/Chiffon/Private/ChiffonCpuSolver.h`



Pelajari:

- CPU simulation context.

- Particle state.

- Skinning input.

- Frame state.

- Asynchronous CPU simulation.

- Parallel particle updates.

- Constraint processing.

- CPU/GPU compatibility behavior.



Identifikasi bagian kode yang mengatur integrasi frame, penyimpanan state, dan pemrosesan solver.



Buat CPU reference solver Aetheria berdasarkan prinsip algoritma yang dapat dipisahkan dari Unreal Engine.



Jangan membawa dependency Unreal seperti `FVector`, `TArray`, `ParallelFor`, atau engine object langsung ke Aetheria.



### 2. Simulation Orchestration



**File:**

- `Source/Chiffon/Private/ChiffonSimulation.cpp`

- `Source/Chiffon/Private/ChiffonSimulation.h`

- `Source/Chiffon/Private/ChiffonSimulationPasses.h`



Pelajari bagaimana Chiffon mengatur urutan pass simulasi.



Perhatikan daftar pass pada `ChiffonSimulationPasses.h`, termasuk:

- `Targets`.

- `Verlet`.

- `Jacobi`.

- `Gather`.

- `Colored`.

- `PinAndCapsule`.

- `Output`.

- `StoreTargets`.

- `ResetLambda`.

- `Tangents`.

- `TriangleContact`.

- `LODTransfer`.

- `BodySkin`.

- `InertiaShift`.

- `StrainLimit`.

- `ShapeJacobi`.

- `ShapeColored`.

- `ShapePose`.

- `ContactBuild`.

- `ContactSolve`.

- `ContactApply`.

- `ContactClamp`.

- `EdgeContactBuild`.

- `EdgeContactSolve`.

- `EdgeCandidates`.

- `EdgeNarrowPhase`.

- `RegionBounds`.

- `RegionPairs`.

- `CoarseStretchDelta`.

- `ProlongStretch`.



Jangan mengimplementasikan semua pass secara otomatis.



Tentukan pass mana yang benar-benar diperlukan untuk tahap awal Aetheria dan mana yang merupakan optimasi lanjutan.



Tujuan utama adalah memahami bagaimana simulasi besar dipecah menjadi operasi yang dapat dijalankan secara terstruktur dan efisien.



### 3. GPU XPBD Simulation



**File:**

`Shaders/Private/ChiffonSimulation.usf`



Ini adalah salah satu referensi kode terpenting.



Baca seluruh shader, bukan hanya bagian awal.



Pelajari:

- Particle buffers.

- Position buffers.

- Previous position.

- Target position.

- Constraint data.

- Stretch solving.

- Bend solving.

- Shape constraints.

- Pinning.

- Collision projection.

- Contact cache.

- Remesh bindings.

- Simulation region.

- GPU dispatch pass.

- Output positions.



Identifikasi bagaimana solver membagi operasi ke dalam GPU passes.



Perhatikan juga penggunaan:

- Jacobi iterations.

- Gather operations.

- Constraint state.

- Lambda reset.

- Collision work buffers.

- Particle skinning.

- Simulation offsets.



Jangan menganggap setiap pass harus dibuat sama di Aetheria. Pertahankan algoritma yang relevan dan sederhanakan bagian yang tidak dibutuhkan.



### 4. Skinning Integration



**File:**

`Shaders/Private/ChiffonSkinning.usf`



Pelajari:

- Bone matrix gathering.

- Bone influence.

- Skinning weights.

- Early skinning.

- Particle positions.

- Previous particle positions.

- Publish output.

- Render vertex update.



**Tujuan:**

Menghubungkan hasil rig/skinning dengan target simulasi XPBD.



Urutan data yang diharapkan:

`Bone Transforms → Skinned Target Positions → XPBD Simulation → Simulation Offsets → Render Mesh`



Simulasi tidak boleh kehilangan hubungan dengan animasi tulang.



### 5. Topology Cooking dan Mesh Reduction



**File:**

`Source/Chiffon/Private/ChiffonCookTopology.cpp`



Pelajari:

- Stretch graph.

- Surface edge construction.

- Coarse simulation topology.

- Fine-to-coarse mapping.

- Interpolation weights.

- Topology reduction.

- Constraint graph generation.



Pahami bagaimana Chiffon mengurangi mesh untuk simulasi tanpa menghilangkan detail render mesh.



**Prinsip penting:**

Simulation mesh boleh lebih sederhana daripada render mesh. Render mesh tetap mempertahankan detail aslinya dan mengikuti gerakan simulation mesh melalui binding/interpolation.



Aetheria perlu memiliki sistem serupa untuk karakter dengan jumlah vertex besar.



Jangan mengurangi kualitas visual hanya demi mempercepat simulasi.



### 6. Collision System



**File:**

- `Shaders/Private/ChiffonContacts.ush`

- `Shaders/Private/ChiffonContactRegions.ush`

- `Shaders/Private/ChiffonEdgeContacts.ush`

- `Source/Chiffon/Private/ChiffonCollisionWork.cpp`



Pelajari:

- Collision candidates.

- Region bounds.

- Region pairs.

- Broad-phase filtering.

- Narrow-phase contact.

- Capsule collision.

- Triangle contact.

- Edge contact.

- Contact cache.

- Penetration correction.



Perhatikan bagaimana region bounds dipakai untuk mengurangi pasangan collision yang harus diperiksa.



Jangan membuat setiap particle memeriksa seluruh mesh.



**Untuk Aetheria:**



Tahap pertama:

- Circle.

- Capsule.

- Plane.

- Segment.



Tahap berikutnya:

- Triangle collision.

- Edge collision.

- Self-collision.

- Region-based broad phase.



Collision abstraction harus dapat digunakan oleh hair, cloth, accessories, dan karakter 3D.



### 7. Simulation Configuration



**File:**

`Manual/Settings.md`



Pelajari implementasi konsep:

- Max Swing Distance.

- Stretch Stiffness.

- Allowed Stretch.

- Bend Stiffness.

- Shape Stiffness.

- Skin Position Stiffness.

- Damping.

- Gravity.

- Movement Inertia.

- Simulation Reduction.

- Thickness.

- Self Collision.

- Wind.

- Per-region settings.



Gunakan konsep konfigurasi ini sebagai dasar desain parameter Aetheria.



Jangan menggunakan angka default Chiffon secara langsung karena satuan, skala karakter, dan timestep Aetheria mungkin berbeda.



### 8. Chiffon Automated Tests



Pelajari file:

- `Source/Chiffon/Private/ChiffonCollisionWorkTests.cpp`

- `Source/Chiffon/Private/ChiffonShapeTests.cpp`

- `Source/Chiffon/Private/ChiffonSolverOptimizationTests.cpp`

- `Source/Chiffon/Private/ChiffonFollowRenderTests.cpp`



Pelajari bagaimana Chiffon menguji solver, collision, dan optimasi.



Gunakan pendekatan serupa untuk membuat regression tests Aetheria.



---
