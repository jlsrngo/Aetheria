[← Index](README.md) · [← Bagian 8](08-shape-grammar-dan-construction-planning.md) · [Bagian 10 →](10-universal-scene-description.md)

---

## 9. DOMAIN EXAMPLES

Contoh berikut menunjukkan cakupan kemampuan. Jangan mengubahnya menjadi katalog preset baru.

### 9.1 Building generator

Satu sistem konstruksi parametrik harus bisa membuat berbagai bangunan.

Contoh JSON:

```json
{
  "type": "building",
  "seed": 4182,
  "dimensions": {
    "width": 18,
    "depth": 12,
    "height": 42,
    "floor_count": 12
  },
  "design": {
    "description": "modern government office",
    "symmetry": "mostly_symmetric",
    "facade": {
      "materials": ["glass", "concrete"],
      "window_pattern": "horizontal_bands",
      "window_density": 0.75
    },
    "entrance": {
      "description": "grand recessed entrance",
      "column_count": 4
    },
    "roof": {
      "form": "flat",
      "equipment": ["antenna", "hvac"]
    }
  }
}
```

Generator harus membangun:

* Main massing.

* Floor divisions.

* Facade panels.

* Window openings/modules.

* Entrance dan columns.

* Roof.

* Stairs/canopy jika diminta.

* Material assignments.

Label semantik hanya menjadi petunjuk, bukan penentu geometri final.

### 9.2 City / environment generator

Harus dapat menggabungkan:

* Terrain.

* Road network.

* Placement regions.

* Buildings.

* Sidewalks.

* Vegetation.

* Street furniture.

* Landmarks.

* Lighting dan atmosphere.

Perhatikan konektivitas jalan dan hindari intersection yang tidak disengaja.

### 9.3 Mechanical assembly generator

Gabungkan:

* Cylinders dan shafts.

* Radial blades.

* Gears.

* Pipes dan bends.

* Frames dan trusses.

* Joints dan fasteners.

* Repeated mechanical modules.

Objek mesin yang belum pernah dibuat sebelumnya harus dapat diuraikan menjadi bagian yang didukung, tanpa membutuhkan preset bernama khusus.

### 9.4 Furniture dan product generator

Dukung:

* Profile-based construction.

* Panels dan frames.

* Repeated supports.

* Joinery-like relationships.

* Rounded edges dan bevels.

* Material assignments.

* Dimension constraints.

### 9.5 Organic dan vegetation generator

Gunakan curves, branching, distributions, surface deformation, dan controlled randomness untuk:

* Trees.

* Shrubs.

* Grass.

* Rocks.

* Clouds.

* Organic abstract shapes.

Jangan mengklaim primitive sederhana mampu menghasilkan semua bentuk artistik organik berkualitas tinggi. Identifikasi kapan sculpting, detailed mesh input, texture generation, atau trained generative model dibutuhkan.

### 9.6 Character generator

Integrasikan dengan sistem karakter, image reconstruction, rigging, hair, dan clothing Aetheria yang sudah ada.

Jangan membangun ulang subsistem tersebut tanpa audit.

Satu gambar referensi tidak mengungkap permukaan tersembunyi. Representasikan uncertainty dan jangan mengklaim rekonstruksi geometri tersembunyi secara akurat.


---

[← Index](README.md) · [← Bagian 8](08-shape-grammar-dan-construction-planning.md) · [Bagian 10 →](10-universal-scene-description.md)
