# Third-Party Attribution (`material-core`)

`core/material-core` adapts and ports CPU material-synthesis, mesh-map baking, compositing, and UV dilation/diffusion algorithms from **TextureCraft** (`https://github.com/storytold/texturecraft`, audited against release `0.7.2` commit `13aef207b565e012e8e2a4c34db2308dced4f945`; commits `cdc6386..13aef207` touched TextureCraft's egui desktop preview/GPU compositor & Windows UNC export dialog with zero algorithmic changes in `core/texel/bake/compose/paint`):

```
Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors
Licensed under either the MIT License or the Apache License, Version 2.0.
```

Adapted modules inside `core/material-core/src/`:
- `blend.rs` — Per-channel & W3C non-separable blend modes and Reoriented Normal Mapping (`crates/core/src/blend.rs`).
- `image_buf.rs` — 8-connected multi-source BFS `DilationMap` UV gutter padding (`crates/texel/src/dilate.rs`) and hierarchical pull-push diffusion (`crates/bake/src/map/diffusion.rs`).
- `maps.rs` — Normal-map curvature, UV-seam smoothing, tangent/world normal, AO, thickness, bent normal, height, position, and ID map baking (`crates/bake/src/map/`).
- `generators.rs` — Procedural wear/dirt/rust/moss/scratch/streak generators, 5 surface projections, and Felzenszwalb-Huttenlocher Euclidean UV border distance transform (`crates/compose/src/`).
- `layers.rs` & `presets/smart_*.json` — Smart masks, mask effect chains, and multi-layer smart material stacks (`crates/engine/src/{smart_masks,materials}.rs`).
- `paint.rs` — Brush stamp & 3D BVH seam-crossing texture painting, symmetry, lazy-mouse strokes, `EyeDepth` visibility, stencils, and clone/smudge pickup (`crates/paint/src/`, `crates/engine/src/paint.rs`).
- `tile.rs` — Sparse 64×64 Copy-on-Write `u16` tile buffer, `TileIdentity`, and fixed-point resampling (`crates/texel/src/{tile.rs, tile_identity.rs}`).
- `colorspace.rs` & `color_math.rs` — Bradford color-space transforms (`Rec.709`, `ACEScg`, `ACES2065`), 12-bit sRGB LUT, OKLab/OKLCh HSL adjustment, and highpass working spaces (`crates/texel/src/colorspace.rs`, `crates/core/src/{oklab.rs, highpass_space.rs}`).
- `micro_detail.rs` — Micro-detail curvature (Sobel/Smooth 7-sigma DoG), 16-direction horizon micro-AO, 8-radius `CurvatureSizes`, and Amanatides-Woo DDA 3D seam padding (`crates/compose/src/{micro_detail/mod.rs, curvature_sizes.rs, seam_padding.rs}`).
- `filters.rs` — Fixed-point 3-pass blur, sharpen, slope blur, warp/directional warp, Euclidean/chessboard bevel, histogram scan, and HSL filters (`crates/compose/src/`).
- `pbr_map.rs` & `pack.rs` — PBR filename detection, engine channel-packing presets, Sobel/Sharp height-to-normal, and 8×8 Bayer ordered dithering (`crates/formats/src/{pbr_map/mod.rs, presets.rs, height_to_normal.rs, export/mod.rs}`).
