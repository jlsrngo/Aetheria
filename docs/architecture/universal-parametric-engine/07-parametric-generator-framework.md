[← Index](README.md) · [← Bagian 6](06-universal-geometry-core.md) · [Bagian 8 →](08-shape-grammar-dan-construction-planning.md)

---

## 7. PARAMETRIC GENERATOR FRAMEWORK

Generator adalah fungsi/node reusable yang menerima parameter terstruktur dan menghasilkan geometry, scene nodes, atau output generator lain.

Generator bukan model jadi yang hanya memiliki sedikit variasi.

Kontrak konseptual:

```typescript
type GeneratorDefinition = {
  id: string;
  version: string;
  inputSchema: unknown;
  outputSchema: unknown;
  evaluate: (input: unknown, context: GeneratorContext) => GeneratorResult;
};

type GeneratorContext = {
  seed: number;
  units: UnitSystem;
  quality: QualitySettings;
  dependencies: GeneratorResolver;
  diagnostics: DiagnosticSink;
};
```

Contoh ini ilustratif. Gunakan bahasa dan arsitektur aktual Aetheria.

### 7.1 Generator requirements

Setiap generator perlu mendukung, jika relevan:

* Typed parameters.

* Default values.

* Range dan constraint validation.

* Deterministic seed.

* Quality/resolution settings.

* Units dan coordinate conventions.

* Dependency resolution.

* Cancellation.

* Progress reporting.

* Diagnostics.

* Versioning.

* Caching.

* Stable output identifiers.

* Serialization.

Generator harus mengembalikan error yang berguna ketika input tidak valid.

### 7.2 Deterministic variation

Input dan seed yang sama harus menghasilkan output yang konsisten.

Gunakan seeded randomness untuk:

* Window variation.

* Building dimensions.

* Vegetation distribution.

* Surface irregularity.

* Prop placement.

* Object variation.

Perubahan seed satu objek tidak boleh mengubah objek lain secara tidak terduga. Gunakan stable per-object seed derivation.

### 7.3 Generator composition

Generator dapat memanggil generator lain melalui resolver yang terkontrol.

Contoh:

```text
CITY GENERATOR
  -> ROAD NETWORK GENERATOR
  -> BUILDING GENERATOR
       -> FLOOR GENERATOR
       -> FACADE GENERATOR
            -> WINDOW PATTERN GENERATOR
       -> ROOF GENERATOR
  -> VEGETATION GENERATOR
  -> STREET FURNITURE GENERATOR
```

Wajib:

* Detect dependency cycles.

* Bound recursion.

* Limit generated nodes and geometry.

* Provide diagnostics.

* Support partial success hanya jika diizinkan.

* Jangan hard-code internal generator lain.


---

[← Index](README.md) · [← Bagian 6](06-universal-geometry-core.md) · [Bagian 8 →](08-shape-grammar-dan-construction-planning.md)
