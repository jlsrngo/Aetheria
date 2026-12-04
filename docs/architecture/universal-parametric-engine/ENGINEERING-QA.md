# Final Engineering Q&A (Part 18/19)

Acuan: [18-final-engineering-questions.md](18-final-engineering-questions.md).

1. **Bagaimana mencegah LLM menulis geometri mentah / kode?**
   - LLM hanya mengisi `ParametricGeneratorSpec` (`family`, `dimensions`, `params`, `operators`, `seed`, `children`, `materialSlots`) pada `stage.props[].generator`. Tidak ada vertex/index array mentah di level intent; pembatasan budget dijalankan di `enforce_mesh_budget` (`65_536` verts/tris).

2. **Bagaimana menghindari ledakan preset / template kaku?**
   - `ParametricFamily` hanya bertindak sebagai *semantic hint* yang memanggil operasi komposabel (`geometry_core` + `grammar`) dan bisa dikombinasikan via `children` (`Composite`) serta `OperatorSpec` (`repeat_grid`, `mirror`, `snap_to_floor`, `subdivide`, `translate`, `scale`, `rotate_y`).

3. **Bagaimana menjamin keamanan graf & determinisme?**
   - `GeneratorRegistry::validate_graph` & `eval_recursive` mendeteksi siklus dengan `BTreeSet<String>` call stack dan membatasi `MAX_RECURSION_DEPTH = 8` (`[PERIKSA]`).
   - Variasi prosedural memakai `SeededRng` (`SplitMix64`) ber-seed eksplisit; cache memakai hash FNV-1a (`hash_generator_spec`) dengan kapasitas `MAX_CACHE_ENTRIES = 256`.

4. **Bagaimana performa saat render multi-frame?**
   - `PropCatalog::cached()` (`OnceLock`) menghapus parse JSON berulang per frame.
   - `ParametricMeshCache` (`get_or_generate_mesh`) men-cache `Arc<MeshData>` di CPU, dan `RigRenderer::has_mesh(mesh_key)` menghindari upload ulang buffer GPU antar frame.
