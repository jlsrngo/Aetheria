# Third-Party Attribution (`material-core`)

`core/material-core` adapts and ports CPU material-synthesis, mesh-map baking, compositing, and UV dilation/diffusion algorithms from **TextureCraft** (`https://github.com/storytold/texturecraft`, commit `cdc6386`):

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
- `paint.rs` — Brush stamp & 3D BVH seam-crossing texture painting (`crates/engine/src/paint.rs`).
