[← Index](README.md) · [← Bagian 3](03-audit-3d-stickman.md) · [Bagian 5 →](05-target-architecture.md)

---

## 4. AUDIT REPOSITORY AETHERIA

Sebelum implementasi, jalankan:

```bash
git status --short
git branch --show-current
git rev-parse HEAD
```

Catat branch dan commit hash.

Cari implementasi yang sudah tersedia:

* Primitive geometry.

* Mesh dan topology.

* Curves dan splines.

* Extrusion dan sweep.

* Boolean operations.

* Subdivision dan remeshing.

* Instancing dan distribution.

* Procedural materials.

* Scene graph dan transforms.

* Asset import/export.

* Image-to-3D.

* Renderer dan viewport.

* JSON schema dan validation.

* MCP/API/workflow integration.

* Existing procedural generators.

Lacak alur eksekusi sebenarnya:

`LLM/API → Schema Validation → Scene Representation → Generator → Geometry Data → Renderer`

Jangan menyatakan fitur sudah diterapkan hanya karena terdapat type, UI field, atau stub. Pastikan alur eksekusinya benar-benar ada.

### 4.1 Hasil audit wajib

Buat:

`docs/procedural/UNIVERSAL_CREATION_AUDIT.md`

Gunakan tabel:

| Field | Informasi |
| :--- | :--- |
| Capability | Fungsi yang tersedia |
| Existing location | File dan symbol aktual |
| Execution path | Bagaimana fungsi dipanggil |
| Current status | Working / Partial / Stub / Absent |
| Limitation | Keterbatasan teknis |
| Reuse decision | Reuse / Extend / Replace / Defer |
| Evidence | File, symbol, dan line number |

Dokumentasikan juga:

* Geometry data structures.

* Renderer dan scene graph.

* Asset formats.

* Browser/WASM/WebGPU boundaries.

* Skill integration mechanism.

* Performance constraints.

* Duplicate implementations.

* Compatibility risks.

Jangan mengarang path, symbol, line number, atau hasil pengujian.


---

[← Index](README.md) · [← Bagian 3](03-audit-3d-stickman.md) · [Bagian 5 →](05-target-architecture.md)
