# Aetheria Asset Engine Audit (Audit A–E & Composable Contract)

> **Tanggal Audit:** 2026-12-04 | **Rujukan:** `docs/architecture/asset-engine/01-AUDIT.md` & `02-ARCHITECTURE-AND-PHASES.md`  
> **Scope Kode:** `core/aetheria-engine/src/{studio/asset_registry.rs,studio/asset_ops.rs,tool/*}` & `core/aetheria-rig/src/{raster_vectorize.rs,cutout_slice.rs,cutout_assist.rs,sprite_clip.rs,asset_manifest.rs,atlas_packer.rs}`

---

## Audit A — Format, Layering, & Vector/Raster Pipelines

- **Terintegrasi Nyata (`ProductionReady` / `ImplementedLimited`):**
  - `studio/asset_registry.rs` (`assets.json` v1): `raster_cutout`, `raster`, `svg`, `model3d` dengan `width`, `height`, `aspect_ratio`, `has_alpha`, `alpha_bbox`, `pivot`, `sha256`, `visual_hash_256`, `palette_top64`.
  - `aetheria_rig::raster_vectorize.rs` + `raster_vectorize_grid.rs`: edge-weighted OKLab quantization (`max_colors`, `PaletteEdits` pinned/excluded), Stage A `grid_snap`, crack-edge contours, Schneider cubic Bezier SVG export & `tiny-skia` PNG upscale.
  - `aetheria_rig::cutout_slice.rs` + `atlas_packer.rs`: border-connected soft-matte keying, 8-connected components, `4px` crop padding, `parts_grid.png` numbered QA, UV atlas packing.
  - `aetheria_rig::cutout_assist.rs`: non-destructive placement proposals + `AdjustmentLedger` (`apply`/`revert_last`/`approve`).
- **Gap Aktual & Batasan Jujur:**
  - Region extraction mengandalkan color-keying + 8-connected components, bukan semantic ML instance segmentation (didokumentasikan eksplisit pada `asset_ops.rs`).
  - Layering multi-layer general 2D editor (blend masks/clipping groups penuh di UI canvas) masih minimal; alur saat ini berorientasi cut-out part tree (`part_tree.rs`) dan `Html2d`/`Svg`/`Shape` stage.

## Audit B — Image Processing Primitives & Composability

- **Sebelum `asset_ops.rs`:** Primitif tersebar di `rig_studio`, `rig_pipeline_cmds`, `mesh_process`, `cutout_slice`, `raster_vectorize`. Pemanggilan tidak memiliki satu amplop input/output seragam yang menandai apakah operasi bersifat **Native CPU/GPU** vs **External Provider** atau apakah `preserve_source` dijamin.
- **Solusi Fase 1 (`studio/asset_ops.rs`):** Menyediakan kontrak `AssetOperationRequest`, `AssetOperationPlan`, `AssetOperationDescriptor` dengan:
  - Batas keamanan eksplisit (`MAX_RASTER_DIM = 8192`, `MAX_OPERATION_STEPS = 32`).
  - Status native vs external provider (`ProviderKind::NativeCpu`, `ProviderKind::NativeGpu`, `ProviderKind::ExternalApi`; varian legacy `OptionalSidecar` telah dihapus).
  - Jaminan non-destructive (`preserve_source = true` default; penolakan `[PERIKSA]` jika output path menimpa input saat `preserve_source == true`).
  - Pelacakan ID aset & dependensi topologis (`AssetOperationKind::DecodeInspect` -> `MatteKeyCleanup` -> `CutoutExtract` -> `VectorizeOklab` -> `PackAtlas` -> `ImageTo3dWorkflow` -> `RegisterManifest`).

## Audit C — AI Capability Discovery & Tool Composition

- Tools AI di `core/aetheria-engine/src/tool/capability.rs` & `catalog.rs` (`rig_studio`, `universal_motion`, `generate_image`, `image_to_3d`, `mesh_process`) tetap dipertahankan tanpa bloat tool baru.
- `studio/asset_ops.rs` menyediakan katalog mesin deklaratif (`discover_asset_operations()`) yang memvalidasi multi-step pipeline sebelum dieksekusi oleh UI atau AI tool wrapper.

## Audit D — Native Generation/3D vs Optional Providers

| Kategori | Implementasi Nyata di Repo | Sifat Eksekusi |
| :--- | :--- | :--- |
| **Native 2D/3D (Zero Network)** | `raster_vectorize`, `cutout_slice`, `sprite_clip`, `forma_bridge` (Forma Engine CSG/CAD/Remesh/Deform/DFM), `auto_weight`, `rigged_glb`, `mesh_process`, `asset_registry`, `asset_manifest` | **Native (Offline, 0 API key)** |
| **Optional 2D Image Gen** | `tool/generate_image.rs` (Gemini / OpenAI) | **External API (Opsional)** — gagal bersih tanpa mematikan fitur native |
| **Unified Image-to-3D Workflow** | `tool/image_to_3d.rs` + `studio/image_to_3d_workflow.rs` | **Native Forma Single-Path** — `Visual Understanding -> UniversalConstructionIR -> Forma Engine + DQS Rigging + Skinned GLB Export` (bypass HTTP sidecar & legacy `visual_hull`/`sdf_extrude` telah dihapus) |

## Audit E — Quality, Reliability, & Security

- **Path Isolation:** Semua resolusi file memakai `contains_path` & `resolve_isolated_path` (`paths.rs`, `tool/path_guard.rs`).
- **Provenance & Anti-Stale:** `asset_manifest.rs` + `rig_pipeline_cmds.rs` mewajibkan SHA-256 `sourceHash` cocok antara `assets.json` dan `review.json` sebelum status `accepted`.
- **Resource Bounds:** `asset_ops.rs` memvalidasi dimensi maks (`8192x8192`), langkah graf maks (`32`), non-empty workspace path, dan melarang silent overwrite.
