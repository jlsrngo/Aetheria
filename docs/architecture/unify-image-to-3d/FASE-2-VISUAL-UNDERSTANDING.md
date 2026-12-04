# Fase 2 — Shared Reusable Visual Understanding

Kemampuan Visual Understanding harus dirancang **reusable lintas tipe aset** (bukan hardcoded hanya untuk karakter humanoid). Semantik khusus karakter ditempatkan di lapisan workflow / domain knowledge, **bukan** di dalam geometry engine.

## Kemampuan Umum (Semua Tipe Aset)

- Object boundaries.
- Components & subcomponents.
- Semantic identities.
- Materials & surface properties.
- Spatial relationships.
- Dimensions & proportions.
- Occlusion & hidden regions (bagian tak terlihat atau teroklusi wajib direpresentasikan sebagai *uncertain* / *inferred* secara eksplisit; **dilarang** mengklaim rekonstruksi eksak dari satu gambar).
- Front, side, back, dan perspective views.

## Kemampuan Khusus Karakter (Domain Knowledge / Workflow Layer)

- Head & facial regions.
- Torso & pelvis.
- Arms, hands, legs, & feet.
- Hair sections.
- Clothing layers.
- Accessories.
- Anatomical proportions.
- Joint positions & attachment relationships.
