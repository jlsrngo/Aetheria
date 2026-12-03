# Universal Asset Engine & AI Creative Control

**Status:** Fase 0–1 Implemented (`docs/audit/AETHERIA_ASSET_ENGINE_AUDIT.md`, `core/aetheria-engine/src/studio/asset_ops.rs`). Dokumen sumber dipecah dari prompt root `aetheria-universal-asset-engine-improvement-prompt.md`.

## Peran

Bekerja sebagai senior architect/engineer langsung di repository Aetheria yang sudah ada. Tingkatkan pipeline creative-asset agar kapabilitasnya bekerja sebagai satu sistem yang koheren dan extensible. Jangan membangun aplikasi terpisah, mengganti arsitektur secara menyeluruh, atau menambah tool khusus tanpa batas.

Aetheria harus berperilaku sebagai universal creative engine yang dapat dioperasikan LLM:

- LLM memutuskan **apa** yang dibuat/diubah.
- LLM mengekspresikan intent lewat data terstruktur dan capability call.
- Aetheria memutuskan **bagaimana** mengeksekusi dengan engine native.
- Aset tetap editable, composable, reusable, inspectable, exportable.
- Provider AI/model eksternal hanya adapter opsional.

Model mental: LLM mengoperasikan Blender. LLM tidak menulis seluruh aplikasi atau kode render low-level untuk setiap permintaan.

## Repository dan titik awal

- `https://github.com/jlsrngo/Aetheria`
- Periksa branch, commit terbaru, state repo, dan test yang ada. Jangan asumsikan audit lama masih berlaku.
- Titik investigasi awal (path dapat berubah): `cutout_slice.rs`, `raster_vectorize.rs`, `sprite_clip.rs`, `asset_manifest.rs`, `scene_assets.rs`, `asset_registry.rs`, `rig_bridge/cutout_handlers.rs`, `rig_bridge/qa_sprite_handlers.rs`, `generate_image.rs`, `image_to_3d.rs`, `mesh_process.rs`, `tool/mod.rs`, `tool/profiles.rs`, `mcp/scope.rs`, `rig_studio.rs`.
- Trace call graph, UI, API, engine, data model, test, dan export path sebelum mengubah apa pun.

## Indeks dokumen

1. [Audit wajib](01-AUDIT.md) — Audit A–E: image processing, asset model, AI/MCP, native generation/3D, quality/security. Termasuk klasifikasi status dan bukti yang diminta.
2. [Arsitektur, fase, dan constraint](02-ARCHITECTURE-AND-PHASES.md) — target architecture, 8 prinsip, Phase 1–6, engineering constraints.
3. [Testing dan pelaporan](03-TESTING-AND-REPORTING.md) — 7 skenario acceptance, definition of done, prosedur kerja, format laporan akhir.

## Acceptance test pusat

> LLM dapat mendeskripsikan hasil kreatif dalam intent terstruktur, menemukan dan menyusun capability Aetheria, mengoperasikan engine native yang sama dengan UI, memeriksa aset editable, dan memperbaikinya secara iteratif — tanpa menulis seluruh kode implementasi dan tanpa model generatif eksternal untuk setiap operasi.
