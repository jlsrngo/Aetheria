[← Index](README.md) · [← Bagian 1](01-mission.md) · [Bagian 3 →](03-audit-3d-stickman.md)

---

## 2. VISI DAN PRINSIP UTAMA

### 2.1 Universal, bukan preset-driven

Aetheria harus mendukung kombinasi bebas dari:

* Primitive geometry.

* Parametric dimensions dan proportions.

* Curves, paths, profiles, dan surfaces.

* Mesh construction dan topology operations.

* Extrusion, sweep, loft, dan subdivision.

* Repetition, distribution, dan instancing.

* Spatial relationships dan constraints.

* Materials, textures, dan surface properties.

* Lighting, camera, dan composition.

* Deformation, rigging, animation, dan physics.

Kategori seperti building, vehicle, character, atau furniture boleh menjadi petunjuk semantik, tetapi tidak boleh memaksa objek menggunakan satu template tetap.

Jangan mengganti daftar preset lama dengan daftar preset baru yang lebih besar.

### 2.2 Composable capabilities

Objek kompleks harus dapat dibangun dari operasi yang reusable.

Contoh:

**Bangunan**

* Main volume.

* Extrusion.

* Floor repetition.

* Facade patterns.

* Openings.

* Columns.

* Stairs.

* Roof geometry.

* Material assignment.

**Kota**

* Terrain.

* Roads.

* Buildings.

* Vegetation.

* Street furniture.

* Spatial layout.

**Mesin**

* Cylinders.

* Shafts.

* Gears.

* Pipes.

* Frames.

* Blades.

* Joints.

**Karakter**

* Anatomical volumes.

* Surface construction.

* Clothing geometry.

* Hair strands.

* Facial features.

* Rigging.

* Materials.

Satu generator boleh memanggil generator lain, tetapi dependency graph harus mendeteksi siklus dan membatasi rekursi.

### 2.3 Browser-first

* Pertahankan browser sebagai lingkungan utama.

* Gunakan renderer dan runtime Aetheria yang sudah ada jika memungkinkan.

* Jangan menjadikan Blender, Unreal, Remotion, atau desktop DCC sebagai runtime dependency.

* CPU fallback harus tetap tersedia.

* WASM dan WebGPU dapat digunakan jika didukung dan terbukti bermanfaat melalui profiling.

* Jangan mengklaim operasi berjalan di GPU jika sebenarnya masih berjalan di CPU.

### 2.4 Preserve existing capabilities

* Audit repository terbaru sebelum melakukan perubahan.

* Jangan mengasumsikan path atau hasil audit lama masih berlaku.

* Jangan menghapus fitur yang sudah berfungsi tanpa pengganti yang tervalidasi.

* Pertahankan kompatibilitas project dan asset.

* Hindari implementasi paralel yang menyelesaikan masalah sama.

* Lakukan migrasi secara bertahap dan terukur.


---

[← Index](README.md) · [← Bagian 1](01-mission.md) · [Bagian 3 →](03-audit-3d-stickman.md)
