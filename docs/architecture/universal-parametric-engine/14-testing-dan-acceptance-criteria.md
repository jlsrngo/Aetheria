[← Index](README.md) · [← Bagian 13](13-performance-dan-scalability.md) · [Bagian 15 →](15-implementation-phases.md)

---

## 14. TESTING DAN ACCEPTANCE CRITERIA

Tes harus memvalidasi perilaku nyata, bukan hanya JSON berhasil dibaca.

### 14.1 Geometry Core

* Primitive dimensions dan transforms.

* Extrusion output dan winding.

* Sweep stability pada path lurus dan melengkung.

* Loft antar profil kompatibel.

* Bevel behavior pada corners.

* Boolean success/failure handling.

* Subdivision validity.

* Mesh validation.

* Degenerate input handling.

### 14.2 Parametric framework

* Schema validation.

* Parameter range validation.

* Deterministic seed behavior.

* Independent per-object variation.

* Dependency graph ordering.

* Cycle detection.

* Recursion dan resource limits.

* Cancellation.

* Cache invalidation.

* Version compatibility.

### 14.3 Composition tests

Buat test scene:

1. Simple house.

2. Multi-floor office building.

3. Asymmetrical building dengan custom facade.

4. Small city block.

5. Mechanical assembly yang tidak memiliki preset khusus.

6. Custom furniture design.

7. Organic/vegetation composition.

8. Mixed-category scene.

Minimal dua tes harus menggunakan kombinasi parameter yang belum pernah ditentukan sebelumnya untuk membuktikan sistem bukan sekadar memilih model tetap.

### 14.4 Browser integration

* Geometry muncul di viewport Aetheria sebenarnya.

* Transform/material/scene data tetap editable jika didukung.

* Save/load mempertahankan hasil.

* Tidak ada required desktop DCC runtime.

* CPU fallback berfungsi.

* Performance dan memory diukur pada scene representatif.

Catat command, environment, dan hasil pengujian aktual. Jangan mengklaim tes lulus jika belum dijalankan.


---

[← Index](README.md) · [← Bagian 13](13-performance-dan-scalability.md) · [Bagian 15 →](15-implementation-phases.md)
