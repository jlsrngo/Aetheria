# Laporan Status Paritas Blender — Workflow & Scene Assembly Pipeline

Tanggal mulai: 2026-12-13 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen spesifikasi: `DOKUMENTASI-WORKFLOW-SCENE-ASSEMBLY-PIPELINE-SETARA-BLENDER.md`
(kernel K-WF1–K-WF20). Indeks domain + aturan kerja: `LAPORAN-STATUS-PARITAS.md`.

Owner utama: `core/scene-core` (collections, view layers, linked datablocks,
library overrides, asset catalog, depsgraph DAG, previs/markers, animation
phases, lip-sync/bake, lookdev, crash-safe sequence pipeline, stamp, assembly,
CLI plan, interchange, persistence/undo, outliner model, production
orchestrator state machine) + `core/render-gpu`/`core/render-cpu` (light
linking/AOV consumers), `core/studio-host` (bridge), `core/llm-runtime`
(orchestrator tool), `apps/` (Outliner/Asset Browser/Render Queue UI).

Pola kerja (keputusan pemilik, sama seperti Compositing): satu kernel =
satu commit terverifikasi → push `origin/main`. Gate per push = test fokus
modul kernel; test crate penuh di akhir fase; `test:fast` 1× di akhir
kampanye. Deviasi dicatat jujur per kernel (parsial dinyatakan parsial).

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| K-WF1 collections + instancing + background set | File baru `core/scene-core/src/collection.rs`: `Collection{id,name,parent,children,objects,hide_viewport/select/render,instance_offset,instance_of,proxy_for_asset_id}` + `CollectionTree{collections,root_id,background_set_id,next_id}` dengan add/link/unlink, set flag hide, `set_instance`, `set_background_set`, `validate()` (integritas referensi + deteksi siklus parent/instance `[CHECK]`), `resolve_objects(mode)` (inheritansi hide per mode Viewport/Render/Select, ekspansi instancing zero-duplikasi dengan offset terakumulasi), `background_objects()` (root set mengabaikan hide_render sendiri, keturunan menghormati), `export_collection`/`import_collection` JSON subtree dengan id baru. Field `UnifiedScene.collections` (serde-default, kedua konstruktor diinisialisasi) | push ini |

Verifikasi K-WF1: `cargo test -p scene-core --lib collection` → 4 passed
(inheritansi hide per mode, instancing offset+[10,0,0] + background set,
siklus parent/instance + duplikat link `[CHECK]`, export/import round-trip
+ serde round-trip).

## Belum dikerjakan (antrean sesuai dokumen spesifikasi)

1. **K-WF2–K-WF20** — antrean sesuai tabel kernel di dokumen spesifikasi
   (view layers/light linking, link/append/packed files, library overrides,
   asset catalog, depsgraph DAG, previs swap, markers/kamera, fase animasi,
   lip-sync/bake, lookdev AOV, crash-safe sequence, stamp, assembly,
   CLI headless, interchange, persistence/undo, outliner, orchestrator LLM,
   UI Studio).
