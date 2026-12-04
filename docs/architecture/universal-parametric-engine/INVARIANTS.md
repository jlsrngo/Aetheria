# Universal Parametric Creation Engine — Architectural Invariants (Part 2/19)

Acuan: [02-visi-dan-prinsip-utama.md](02-visi-dan-prinsip-utama.md).

1. **Universal, Bukan Preset-Driven:**
   - Kategori (`building`, `vehicle`, `character`, `furniture`, `machine`, `road`, `tree`) adalah *semantic hint*, bukan kunci template tunggal.
   - Semua objek kompleks dibangun dari komposisi primitif, kurva/profil, operasi topologi (`extrude`, `revolve`, `sweep`, `loft`, `subdivide`), pengulangan (`repeat_grid`, `mirror`, `along_path`), dan aturan spasial.

2. **Composable Capabilities & Cycle Guard:**
   - Generator dapat memanggil sub-generator secara terkomposisi, namun dependency graph wajib mendeteksi siklus (`HashSet<String>` call stack) dan membatasi kedalaman rekursi (`MAX_RECURSION_DEPTH = 8`) dengan error eksplisit `[PERIKSA]`.

3. **Browser-First & CPU Fallback:**
   - Seluruh operasi geometri inti berjalan di pure-Rust CPU (`MeshData`) tanpa ketergantungan Blender, Unreal, atau desktop DCC.
   - Tidak ada klaim eksekusi GPU untuk operasi yang masih berjalan di CPU; upload GPU tetap melalui `RigRenderer::upload_mesh`.

4. **Preserve Existing Capabilities & Backward Compatibility:**
   - `PropSpec` tanpa `generator` tetap memakai jalur `PropCatalog` / `stage.rs` yang sudah ada.
   - Semua field baru pada skema menggunakan `#[serde(default, skip_serializing_if = ...)]` agar JSON proyek lama tetap valid dan deterministik.
