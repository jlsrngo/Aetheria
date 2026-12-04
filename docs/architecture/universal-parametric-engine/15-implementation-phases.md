[← Index](README.md) · [← Bagian 14](14-testing-dan-acceptance-criteria.md) · [Bagian 16 →](16-required-deliverables.md)

---

## 15. IMPLEMENTATION PHASES

Jangan mengimplementasikan semuanya dalam satu rewrite besar.

### Phase 0 — Repository dan skill audit

Deliverable:

`docs/procedural/UNIVERSAL_CREATION_AUDIT.md`

Tidak ada perubahan kode pada fase ini.

### Phase 1 — Architecture dan schema

Deliverable:

* `docs/procedural/UNIVERSAL_CREATION_ARCHITECTURE.md`

* `docs/procedural/SCENE_DESCRIPTION_SCHEMA.md`

* Migration plan untuk format scene/project yang ada.

Jangan membuat geometry system duplikat.

### Phase 2 — Geometry capability foundation

Implementasikan operasi geometri yang paling berguna berdasarkan hasil audit.

Prioritaskan operasi yang membuka banyak jenis konstruksi.

### Phase 3 — Parametric generator framework

Implementasikan:

* Typed parameters.

* Deterministic seeds.

* Dependency resolution.

* Diagnostics.

* Resource limits.

* Caching.

### Phase 4 — Shape grammar dan construction planning

Tambahkan reusable composition rules dan constraint-aware construction.

### Phase 5 — First migration: 3D-stickman

Migrasikan kapabilitas yang berguna:

* Environment construction.

* Building construction.

* Prop/object construction.

* Character construction jika kompatibel.

* Scene layout.

* Camera/composition.

* Rendering integration.

Pertahankan output lama sampai parity pengganti terbukti.

### Phase 6 — Demonstrate universality

Buat test scene untuk architecture, city/environment, machinery, furniture, organic forms, dan custom combinations.

### Phase 7 — Editor dan LLM integration

Ekspos safe JSON/API/MCP operations untuk:

* Creation.

* Preview.

* Refinement.

* Regeneration.

LLM tidak perlu mengetahui detail implementasi internal.


---

[← Index](README.md) · [← Bagian 14](14-testing-dan-acceptance-criteria.md) · [Bagian 16 →](16-required-deliverables.md)
