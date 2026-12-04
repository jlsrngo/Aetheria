[← Index](README.md) · [← Bagian 7](07-parametric-generator-framework.md) · [Bagian 9 →](09-domain-examples.md)

---

## 8. SHAPE GRAMMAR DAN CONSTRUCTION PLANNING

Parametric modeling mengatur dimensi dan hubungan. Shape grammar mengatur bagaimana bentuk kompleks dipecah dan dirakit.

Aetheria perlu mendukung keduanya.

### 8.1 Grammar model

Grammar rule dapat mendeskripsikan:

* Component.

* Child components.

* Spatial relationships.

* Repetition rules.

* Constraints.

* Optional branches.

* Geometry operations.

* Material assignments.

Contoh:

```text
BUILDING
  -> FOUNDATION + MAIN_MASS + ROOF

MAIN_MASS
  -> FLOOR_STACK

FLOOR_STACK
  -> REPEAT(FLOOR_MODULE, floor_count)

FLOOR_MODULE
  -> WALLS + FACADE + OPENINGS

FACADE
  -> REPEAT(WINDOW_MODULE, facade_pattern)
```

Grammar tidak boleh menjadi daftar rigid tipe bangunan. Pengguna harus bisa menggabungkan aturan secara bebas.

### 8.2 Constraint-aware construction

Dukung hubungan:

* Component A attached to component B.

* Object A above object B.

* Two components share an axis.

* Components align to a surface.

* Repeated elements maintain spacing.

* Door opening fits inside a wall.

* Staircase connects two elevations.

* Support reaches a structural surface.

Jika constraints bertentangan, laporkan konflik. Jangan diam-diam mengubah geometri tanpa kebijakan yang jelas.

### 8.3 Construction planner

Untuk desain kompleks:

1. Parse dan validate intent.

2. Identifikasi capabilities yang dibutuhkan.

3. Bangun dependency graph.

4. Resolve parameters dan units.

5. Evaluasi urutan konstruksi.

6. Generate geometry.

7. Validate output.

8. Assemble scene graph.

9. Hasilkan diagnostics dan preview.

Planner tidak boleh mengklaim operasi yang belum didukung. Jika capability belum tersedia, kembalikan capability gap secara terstruktur.


---

[← Index](README.md) · [← Bagian 7](07-parametric-generator-framework.md) · [Bagian 9 →](09-domain-examples.md)
