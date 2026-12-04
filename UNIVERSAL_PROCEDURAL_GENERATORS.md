# Universal Procedural Generators — Rencana Implementasi Aetheria

> Dokumentasi arsitektur untuk mengganti katalog prop statis (`prop_catalog.json` 14 item) dengan **sistem generator berparameter universal** (family + operator + layout + asset ref) agar LLM ringan dan fleksibel.

---

## 1. Kondisi Asli (Baseline)

| File | Peran | Masalah |
|------|-------|---------|
| `core/aetheria-rig/src/world_catalog.rs` | `PropCatalog::load_embedded()` memuat `prop_catalog.json` | Dipanggil **tiap frame** di `emit_data_prop:259` → parse JSON berulang |
| `core/aetheria-rig/src/stage.rs:490` | `append_prop` → `emit_data_prop` | Dipanggil per-prop per-frame saat render |
| `core/aetheria-rig/assets/prop_catalog.json` | 14 `PropDef` statis (kotak/bola) | Tidak ada generator, parameter, operator, layout |
| `core/aetheria-rig/src/schema.rs:454` | `PropSpec` — hanya referensi `kind: String` | Tidak ada field untuk generator params |

**Tidak ada** `dunia.py`, `_gedung_latar`, skill `.aetheria/skills/mg-*` di workspace ini.

---

## 2. Visi Target: Empat Lapisan Universal

| Lapisan | Apa | Representasi Data |
|---------|-----|-------------------|
| **1. Generator Family** | ~8 angka per keluarga: denah, lantai, tinggi lantai, grid jendela, atap, pintu, slot palet, seed | `GeneratorSpec` enum (tagged union) per family |
| **2. Operator** | `repeat/grid`, `mirror`, `along_path`, `inset`, `facade_division` (shape grammar) | `Operator { kind, args }` di dalam `GeneratorSpec` |
| **3. Layout** | Lebar jalan, jumlah blok, rentang tinggi, seed → deterministic placement | `LayoutSpec { street_width, block_count, height_range, seed }` |
| **4. Pintu Keluar** | glTF ref (`sdf_mesh:`) atau sidecar `image_to_3d` | Sudah ada: `PropSpec.kind = "sdf_mesh:path.glb"` |
| **Gate** | 4 sudut screenshot + geometry lint (window-in-wall, door ~2.1m, no floating) | Validasi terpisah, bukan bagian render loop |

---

## 3. Rencana Implementasi Bertahap

### Phase 0 — Cache & Perf (1–2 jam) ✅ **PRIORITAS TERTINGGI**
```rust
// world_catalog.rs: OnceLock cache
static PROP_CATALOG: OnceLock<PropCatalog> = OnceLock::new();
pub fn catalog() -> &'static PropCatalog { PROP_CATALOG.get_or_init(|| PropCatalog::load_embedded()) }
```
- Hapus parse JSON tiap frame
- Tidak mengubah API, hanya memperbaiki perf
- **Harus selesai sebelum Phase 1**

### Phase 1 — Generator Family Schema (1–2 hari)
**File baru:** `core/aetheria-rig/src/generator.rs`  
**Extend:** `schema.rs` → `PropSpec`

```rust
// schema.rs extension
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropSpec {
    pub id: String,
    pub kind: String,
    // ... existing fields
    #[serde(default)]
    pub generator: Option<GeneratorSpec>,  // NEW
    #[serde(default)]
    pub layout: Option<LayoutSpec>,        // NEW (opsional, untuk lot placement)
}

// Tagged union per family
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "family")]
pub enum GeneratorSpec {
    Building(BuildingParams),
    Roof(RoofParams),
    Road(RoadParams),
    Tree(TreeParams),
    Vehicle(VehicleParams),
    Furniture(FurnitureParams),
    Custom(CustomGeneratorParams),  // fallback untuk glTF/image_to_3d
}

// BuildingParams contoh
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildingParams {
    pub footprint: [f32; 2],        // width, depth
    pub floor_count: u32,
    pub floor_height: f32,
    pub window_grid: [u32; 2],      // cols, rows per floor
    pub roof_type: RoofType,
    pub entry: EntrySpec,
    pub palette_slots: Vec<String>, // material slot names
    pub seed: u64,
    #[serde(default)]
    pub operators: Vec<Operator>,   // repeat, mirror, along_path, inset, facade_division
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operator {
    pub kind: String,               // "repeat_grid" | "mirror" | "along_path" | "inset" | "facade_division"
    pub args: serde_json::Value,    // parameter per operator
}
```

### Phase 2 — Generator Runtime (2–3 hari)
**File:** `core/aetheria-rig/src/generator.rs`

```rust
pub fn emit_generator_prop(
    generator: &GeneratorSpec,
    base: Vec3,
    rot: Quat,
    scale: f32,
    ol: [f32; 4],
    project_root: Option<&Path>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> Result<(), String> {
    // 1. Generate base parts dari family params
    let mut parts = match generator {
        GeneratorSpec::Building(p) => generate_building(p),
        GeneratorSpec::Tree(p) => generate_tree(p),
        // ...
    }?;
    
    // 2. Apply operators berurutan
    for op in generator.operators() {
        parts = apply_operator(op, parts)?;
    }
    
    // 3. Emit ke DrawItem (mirip emit_data_prop tapi dari parts tergenerasi)
    for part in parts { ... }
    Ok(())
}

// Cache hasil generator per (kind, params_hash, scale)
static GENERATOR_CACHE: OnceLock<DashMap<u64, Vec<PropPartDef>>> = OnceLock::new();
```

**Integrasi ke `emit_data_prop`:**
```rust
pub fn emit_data_prop(...) {
    if let Some(gen) = &prop.generator {
        return emit_generator_prop(gen, base, rot, s, ol, project_root, renderer, out);
    }
    // fallback ke katalog statis (existing logic)
}
```

### Phase 3 — Operators (1–2 hari)
Implement `apply_operator(op: &Operator, parts: Vec<PropPartDef>) -> Result<Vec<PropPartDef>>`:

| Operator | Args Contoh | Deskripsi |
|----------|-------------|-----------|
| `repeat_grid` | `{count: [3,2], spacing: [2.0, 3.0]}` | Ulangi parts dalam grid 3D |
| `mirror` | `{axis: "x", offset: 1.5}` | Mirror parts di sumbu X/Y/Z |
| `along_path` | `{path: [[0,0,0],[10,0,0]], spacing: 2.0}` | Tempel parts di sepanjang polyline |
| `inset` | `{distance: 0.1}` | Inset faces (fasad jendela/pintu) |
| `facade_division` | `{rules: [...]}` | Shape grammar sederhana untuk fasad |

### Phase 4 — Layout System (1–2 hari)
**File:** `core/aetheria-rig/src/layout.rs`

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutSpec {
    pub street_width: f32,
    pub block_count: [u32; 2],      // blocks X, blocks Z
    pub height_range: [f32; 2],     // min, max building height
    pub lot_size: [f32; 2],         // lot width, depth
    pub seed: u64,
    pub building_generators: Vec<GeneratorSpec>,  // pool generator gedung
    pub tree_generators: Vec<GeneratorSpec>,
    pub lamp_generators: Vec<GeneratorSpec>,
    pub prop_density: f32,          // 0.0–1.0
}

pub struct LayoutEngine;
impl LayoutEngine {
    pub fn place_lots(spec: &LayoutSpec) -> Vec<LotPlacement> { ... }
}

#[derive(Debug, Clone)]
pub struct LotPlacement {
    pub transform: (Vec3, Quat, f32),  // pos, rot, scale
    pub generator: GeneratorSpec,      // generator untuk lot ini
    pub lot_type: LotType,             // Building | Tree | Lamp | Empty
}
```

**Output** → `Vec<PropSpec>` yang dikirim ke `StageSpec.props`.

### Phase 5 — Validation Gate (1 hari)
**File:** `core/aetheria-rig/src/validator.rs`

```rust
#[derive(Debug, Serialize)]
pub struct ValidationReport {
    pub errors: Vec<ValidationError>,
    pub warnings: Vec<ValidationWarning>,
    pub stats: SceneStats,
}

pub fn validate_scene(spec: &RigFilmSpec) -> ValidationReport {
    // 1. Window in wall check
    // 2. Door height ~2.1m
    // 3. No floating parts (AABB intersect ground)
    // 4. Part count budget
    // 5. didYouMean untuk kind tidak dikenal (reuse PropCatalog::closest_kinds)
}
```

---

## 4. Contoh Penggunaan (Setelah Selesai)

### JSON PropSpec dengan Generator
```json
{
  "id": "gedung_utama",
  "kind": "building",
  "pos": [0, 0, 0],
  "generator": {
    "family": "Building",
    "footprint": [8, 12],
    "floor_count": 5,
    "floor_height": 3.2,
    "window_grid": [4, 2],
    "roof_type": "flat",
    "entry": { "position": "front_center", "width": 1.2, "height": 2.1 },
    "palette_slots": ["wall", "window_frame", "door"],
    "seed": 12345,
    "operators": [
      { "kind": "repeat_grid", "args": { "count": [1, 1], "spacing": [0, 0] } },
      { "kind": "facade_division", "args": { "rules": "..." } }
    ]
  }
}
```

### JSON Layout Spec (City Block)
```json
{
  "stage": {
    "preset": "city_day",
    "layout": {
      "street_width": 10,
      "block_count": [4, 3],
      "height_range": [6, 25],
      "lot_size": [10, 15],
      "seed": 42,
      "building_generators": [
        { "family": "Building", "footprint": [8, 12], "floor_count": 3, "floor_height": 3.2, "seed": 1 },
        { "family": "Building", "footprint": [10, 10], "floor_count": 5, "floor_height": 3.5, "seed": 2 }
      ],
      "tree_generators": [{ "family": "Tree", "species": "oak", "seed": 3 }],
      "lamp_generators": [{ "family": "Lamp", "type": "street", "seed": 4 }]
    }
  }
}
```

---

## 5. Estimasi Timeline

| Phase | Durasi | Dependensi |
|-------|--------|------------|
| 0. Cache | 1–2 jam | — |
| 1. Schema | 1–2 hari | Phase 0 |
| 2. Runtime | 2–3 hari | Phase 1 |
| 3. Operators | 1–2 hari | Phase 2 |
| 4. Layout | 1–2 hari | Phase 2 |
| 5. Validator | 1 hari | Phase 2–4 |
| **Total** | **6–11 hari** | — |

---

## 6. Catatan Teknis

- **Backward compatibility**: Prop tanpa `generator` tetap pakai katalog statis (`prop_catalog.json`)
- **Determinism**: Semua generator pakai `seed` → output deterministik untuk render farm / snapshot testing
- **Budget**: `PartCountBudget` di validator mencegah eksploitasi (mis. 10k parts per scene)
- **Hot-reload**: Generator cache keyed by `params_hash` → edit JSON → reload otomatis
- **LLM-friendly**: Schema JSON Schema-ready, `didYouMean` untuk typo family/operator

---

## 7. Status Checklist

- [x] **Phase 0**: `OnceLock` cache di `PropCatalog::cached()` (`world_catalog.rs`)
- [x] **Phase 1**: `ParametricGeneratorSpec` + extend `PropSpec.generator` di `schema.rs`
- [x] **Phase 2**: `parametric/` runtime (`geometry_core`, `generator`, `domains`, `scene_desc`) + integrasi `stage.rs`
- [x] **Phase 3**: Grammar operators (`repeat_grid`, `mirror`, `along_path`, `facade_division`, `snap_to_floor`)
- [x] **Phase 4**: Bounded `OnceLock` mesh cache (`parametric/cache.rs`) + `DescriptiveStyleSpec`
- [x] **Phase 5**: `qa_loop.rs` lint + `parametric_engine_gate.rs` integration test
- [ ] **Docs**: Update `AGENTS.md` / `CODING-STANDARDS.md` dengan pola baru
- [ ] **Tests**: Visual regression untuk 3 family (building, tree, road)

---

> **Next Action**: Mulai **Phase 0** (cache) sekarang? Atau review schema Phase 1 dulu?

---

## 8. Spesifikasi Lengkap — Universal Parametric Creation Engine (19 Bagian)

Dokumen spesifikasi penuh (`aetheria_universal_parametric_creation_engine.md`) telah dipecah menjadi 19 bagian di [`docs/architecture/universal-parametric-engine/README.md`](docs/architecture/universal-parametric-engine/README.md):

1. [01 — Mission](docs/architecture/universal-parametric-engine/01-mission.md)
2. [02 — Visi dan Prinsip Utama](docs/architecture/universal-parametric-engine/02-visi-dan-prinsip-utama.md)
3. [03 — Audit 3D-Stickman](docs/architecture/universal-parametric-engine/03-audit-3d-stickman.md)
4. [04 — Audit Repository Aetheria](docs/architecture/universal-parametric-engine/04-audit-repository-aetheria.md)
5. [05 — Target Architecture](docs/architecture/universal-parametric-engine/05-target-architecture.md)
6. [06 — Universal Geometry Core](docs/architecture/universal-parametric-engine/06-universal-geometry-core.md)
7. [07 — Parametric Generator Framework](docs/architecture/universal-parametric-engine/07-parametric-generator-framework.md)
8. [08 — Shape Grammar dan Construction Planning](docs/architecture/universal-parametric-engine/08-shape-grammar-dan-construction-planning.md)
9. [09 — Domain Examples](docs/architecture/universal-parametric-engine/09-domain-examples.md)
10. [10 — Universal Scene Description](docs/architecture/universal-parametric-engine/10-universal-scene-description.md)
11. [11 — Descriptive Style System](docs/architecture/universal-parametric-engine/11-descriptive-style-system.md)
12. [12 — Quality dan Refinement Loop](docs/architecture/universal-parametric-engine/12-quality-dan-refinement-loop.md)
13. [13 — Performance dan Scalability](docs/architecture/universal-parametric-engine/13-performance-dan-scalability.md)
14. [14 — Testing dan Acceptance Criteria](docs/architecture/universal-parametric-engine/14-testing-dan-acceptance-criteria.md)
15. [15 — Implementation Phases](docs/architecture/universal-parametric-engine/15-implementation-phases.md)
16. [16 — Required Deliverables](docs/architecture/universal-parametric-engine/16-required-deliverables.md)
17. [17 — Strict Engineering Rules](docs/architecture/universal-parametric-engine/17-strict-engineering-rules.md)
18. [18 — Final Engineering Questions](docs/architecture/universal-parametric-engine/18-final-engineering-questions.md)
19. [19 — Definition of Success (+ Core Principle)](docs/architecture/universal-parametric-engine/19-definition-of-success.md)
