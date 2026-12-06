# Aturan & Arah Pengerjaan Aetheria Material (WAJIB)

Dokumen ini adalah pedoman permanen untuk pengembangan kernel material & tekstur **Aetheria Material** (`core/material-core`, `core/material-lang`, `grammar/aetheria_material.gbnf`) sebagai pasangan keempat yang simetris dengan **Forma**, **Rig**, dan **Motion**.

---

## 1. Arsitektur 4 Kernel Simetris (Pure CPU, Deterministik, WASM-Safe)

| Domain | Kernel Matematika | Bahasa & Evaluator Transaksional | Grammar Formal (LLM) |
|---|---|---|---|
| **Geometri 3D** | `core/forma-core` | `core/forma-lang` | `grammar/forma_pipe.gbnf` |
| **Rigging & Skinning** | `core/rig-core` | `core/rig-lang` | `grammar/aetheria_rig.gbnf` |
| **Motion & Fisika** | `core/motion-core` | `core/motion-lang` | `grammar/aetheria_motion.gbnf` |
| **Material & Tekstur** | `core/material-core` | `core/material-lang` | `grammar/aetheria_material.gbnf` |

> **`core/aetheria-render`** tetap bertugas sebagai GPU Renderer (`wgpu`/WGSL) & glTF/VRM runtime. Sintesis material, baking PBR/ORM, dan perhitungan sinyal permukaan wajib berjalan di CPU (`material-core` + `forma-core`), terpisah dari kode GPU.

---

## 2. Prinsip Utama Aetheria Material

1. **Bebas dari Hardcoded Object Nouns (Generik 100%).**
   - `core/material-core/src` dan `core/material-lang/src` **dilarang** mengandung logika pencabangan berdasarkan nama objek (mis. kategori pakaian, anatomi, atau prop).
   - Semua preset hidup sebagai graf data JSON di `core/material-core/presets/*.json` atau dokumen eksternal `.material.json`. Material baru harus bisa dimuat dari JSON tanpa mengubah kode Rust.
2. **Material IR (`MaterialGraph`) & Bahasa Material-Pipe (`grammar/aetheria_material.gbnf`).**
   - Graf DAG asiklis dengan koordinat 3D ruang objek secara default (`noise` Value/Perlin/Worley/Ridged, `warp`, `gradient`, `stretch`, `stripes`, `weave`, `cells`, `sdf`, `repeat`, math, dan blend).
   - Selektor binding (`tag`, `part` persis, `mat_id`, `group`, `all`) memilih permukaan dari data topologi Forma tanpa tebakan substring; bagian tanpa binding tetap memakai `Material` konstanta Forma.
   - Evaluasi melalui `material-lang::eval_material_doc` bersifat **transaksional penuh**: error parsing, siklus, param non-finit, atau referensi hilang memicu *rollback* lengkap dan galat `[PERIKSA] <path>`.
3. **Menyatu dengan Geometri Forma (`surface_signals` + Baker 3D).**
   - Mengonsumsi sinyal geometri per-vertex dari `forma_core::enhanced::surface_signals` (`curvature`, `ao`, `boundary_dist`, `axis_height`, `edge_wear`) sebelum rasterisasi konservatif di ruang UV.
   - Peta normal diturunkan lewat beda hingga medan `height` di **bidang tangen 3D** (konvensi OpenGL Y+ & `TANGENT.w` glTF 2.0), diikuti *gutter dilation* agar bebas seam dan artefak tepi.
   - Bagian bertekstur yang belum ber-UV wajib melalui `forma_core::uv::unwrap_lscm_with_policy` sebelum bake dan binding kulit; dilarang melakukan fallback proyeksi silindris diam-diam di exporter.
4. **Tanpa Pencahayaan Terbakar & Kontrak Kanal Penuh.**
   - Preset material tidak boleh membakar highlight atau bayangan terarah ke albedo kecuali diminta eksplisit (`bake_lighting_into_albedo: true`).
   - Seluruh kanal keluaran (`albedo` sRGB, `normal` linear, `orm` R=AO/G=roughness/B=metallic linear, optional `emissive` sRGB) wajib aktif dikonsumsi oleh GLB exporter (`rigged_glb.rs`), loader (`gltf_model.rs`), dan shader (`toon.wgsl` / `toon_gbuffer.wgsl`).
   - Fitur 2D berjangkar (mis. `anchored_visage`) dievaluasi lewat bingkai `SdfFrame::Anchored` berorientasi 3D, bukan fraksi UV keras.

---

## 3. Batas Tanggung Jawab

- **Forma (`forma-core`/`forma-lang`)**: membangun geometri dan menghitung sinyal geometri murni (`surface_signals.rs`) serta unwrap UV LSCM.
- **Material (`material-core`/`material-lang`)**: menyusun graf IR material, memvalidasi selektor, melakukan rasterisasi bake PBR/ORM/normal ke peta UV, dan mengevaluasi invarian G1–G10.
- **Render (`aetheria-render`)**: membaca tekstur `TANGENT` + PBR/ORM/normal/emissive dengan format warna GPU yang tepat (`Rgba8UnormSrgb` vs `Rgba8Unorm`) untuk rendering cel/stylized/PBR.
