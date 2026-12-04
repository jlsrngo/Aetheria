# Audit 3D-Stickman vs Workspace Aetheria (Part 3/19)

Acuan: [03-audit-3d-stickman.md](03-audit-3d-stickman.md).

## Temuan di Workspace (`ArunakiNexus`)
- **File eksternal `3D-stickman` (`engine3d.py`, `dunia.py`, `benda.py`, `tokoh.py`):** Tidak ada di workspace ini (`git ls-files "*stickman*" "*dunia*" "*benda*" "*tokoh*"` kosong). Seluruh Python di repo hanya `core/ref_extractor/*.py`.
- **Padanan Rust yang sudah ada di `core/aetheria-rig/src/`:**
  1. **Primitif geometri (`mesh.rs`):** `uv_sphere`, `capsule`, `tapered_limb`, `box_mesh`, `curved_face_patch`, `ground_quad`, `quad_25d`.
  2. **Stage & prop statis (`stage.rs`, `world_catalog.rs`):** `PropCatalog` (14 `PropDef` kotak/silinder/bola), backdrop/sky/road/ground, serta `sdf_mesh:` & `PropPartDef`.
  3. **Karakter (`skeleton.rs`, `character_blueprint.rs`, `unified_anime_base.rs`, `sdf_extrude.rs`):** `WorldSkeleton` 22 tulang, `CharacterBlueprintSpec` (lathe/tube/sdfExtrude), `UnifiedAnimeRig` DQS skinning.
- **Celah utama dibanding spesifikasi `03-audit-3d-stickman.md`:**
  - Belum ada operasi geometri parametrik universal (`extrude_profile`, `revolve_profile`, `sweep_along_path`, `loft_profiles`, `subdivide`).
  - Belum ada shape grammar (`repeat_grid`, `mirror`, `along_path`, `inset`, `facade_division`).
  - `PropCatalog::load_embedded()` dipanggil berulang per frame di `world_catalog.rs`.
