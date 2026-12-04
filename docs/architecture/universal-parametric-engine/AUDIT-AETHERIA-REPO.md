# Audit Repository Aetheria — Geometri, Stage, & Skema (Part 4/19)

Acuan: [04-audit-repository-aetheria.md](04-audit-repository-aetheria.md).

## Inventaris Modul Terukur (`core/aetheria-rig/src/`)

| Berkas | Baris | Kemampuan Saat Ini | Celah untuk Engine Parametrik |
|---|---|---|---|
| `mesh.rs` | 311 | `Vertex`, `MeshData`, `compute_welded_smooth_normals`, `uv_sphere`, `capsule`, `tapered_limb`, `box_mesh`, `curved_face_patch`, `ground_quad`, `quad_25d` | Belum ada `cone`, `torus`, `extrude`, `revolve`, `sweep`, `loft`, `subdivide` |
| `world_catalog.rs` | 326 | `PropCatalog::load_embedded()` (14 prop statis), `emit_data_prop` | `load_embedded()` parse JSON berulang tiap pemanggilan frame (perlu `OnceLock`) |
| `stage.rs` | 466 | `append_prop`, `sdf_mesh:` lookup, road/sky/floor cards | Belum ada pemanggilan `ParametricGeneratorSpec` + cache hasil tessellation |
| `schema.rs` | 946 | `PropSpec` (`id`, `kind`, `pos`, `yaw`, `scale`, `seat_height`, `color`, `keys`, `attach_to`) | Belum ada field opsional `generator` pada `PropSpec` |
| `character_blueprint.rs` | 783 | Konstruksi part karakter (lathe, tube, `sdfExtrude`, mirror) | Khusus karakter; belum di-generalize ke prop/arsitektur/mesin |
| `sdf_extrude.rs` | 778 | Ekstrusi kontur 2D SDF + Laplacian smoothing | Khusus siluet 2D; belum mendukung profil+path 3D umum |
