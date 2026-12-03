# Audit Aetheria & Arsitektur Terpadu

## PART 3 — AETHERIA SOURCE AUDIT



Sebelum implementasi, audit source code Aetheria yang terbaru.



Jangan berasumsi nama modul lama masih berlaku. Periksa struktur repository dan branch aktif.



Mulai dengan menelusuri implementasi berikut yang sudah pernah ditemukan:



### Image dan Layer Processing

- `core/aetheria-rig/src/cutout_slice.rs`

- `core/aetheria-rig/src/cutout_assist.rs`

- `core/aetheria-rig/src/raster_vectorize.rs`

- `core/aetheria-rig/src/sprite_clip.rs`



Audit:

- Segmentation.

- Cutout.

- Layer output.

- Mask.

- Raster/vector conversion.

- Sprite data.



### Asset Management

- `core/aetheria-rig/src/asset_manifest.rs`

- `core/aetheria-rig/src/scene_assets.rs`

- `core/aetheria-engine/src/studio/asset_registry.rs`



Audit:

- Asset lifecycle.

- Metadata.

- Layer references.

- Asset persistence.

- Character package integration.



### Rig dan Studio Integration

- `core/aetheria-rig/src/sprite_actor.rs`

- `core/aetheria-engine/src/studio/rig_bridge/cutout_handlers.rs`

- `core/aetheria-engine/src/studio/rig_bridge/qa_sprite_handlers.rs`

- `core/aetheria-engine/src/tool/rig_studio.rs`



Audit:

- Existing rig.

- Sprite actor.

- Cutout binding.

- Part hierarchy.

- Character preview.

- Animation QA.



### Mesh dan Physics



Cari semua implementasi yang berkaitan dengan:

- Mesh generation.

- Mesh processing.

- Vertex weights.

- Skeleton.

- Skinning.

- Deformation.

- Physics.

- Collision.

- GPU runtime.

- Browser renderer.



Mulai juga dari:

`core/aetheria-engine/src/tool/mesh_process.rs`



Cari modul terkait lainnya menggunakan symbol search.



Jangan membuat solver, rig system, atau asset manager baru jika implementasi yang sesuai sudah tersedia.



Setiap keputusan reuse, refactor, atau pembuatan modul baru harus disertai bukti kode.



---



## PART 4 — UNIFIED AETHERIA ARCHITECTURE



Gabungkan kedua pendekatan ke dalam satu arsitektur.



### 1. Character Creation Pipeline



```text

Reference Image

↓

AI Character Analysis

↓

Character Blueprint JSON

↓

Layer Reconstruction

↓

Mesh Generation

↓

Rig Generation

↓

Skinning Weights

↓

Deformation Runtime

↓

XPBD Simulation

↓

Collision and External Forces

↓

Browser Rendering

↓

Editable Character Asset
