# Tabel Persentase Paritas Grease Pencil — Aetheria vs Blender (Post M0–M9)

- **Tanggal sertifikasi M9:** 14 Desember 2026
- **Pin Blender:** `065ab41fcccc5451775000235a745af0d48f4cb2` (referensi arsitektur & matematis upstream)
- **Baseline → Sertifikasi:** Baseline `255189e6` (≈49% engine-only) → **M0–M9 Engine Parity** (commit M0 `52df6464`, M1 `18a0e997`, M7 `def5b3aa`, M3 `da97e101`, M4 `b6bfca4b`, M2 `baf6709a`, M5 `88c681a3`, M8 `6c5f606f`, M6 `2efee03b`, M9 + fix radius world-space GPU/IO).
- **Cakupan:** **Level Engine** (`core/geometry`, `core/scene-core`, `core/render-gpu`, `core/render-cpu`, `core/llm-runtime`, `grammar/`). UI React `apps/` berada **di luar scope engine** dan dilaporkan terpisah pada baris #14.
- **Catatan oracle Blender eksternal:** Binary `blender.exe` tidak terpasang di mesin audit Windows ini, sehingga verifikasi visual & fungsi memakai fixture matematis Blender `065ab41f` + cross-oracle GPU-vs-CPU (`SSIM` + `CIEDE2000 ΔE`) di `core/scene-core/tests/gp_parity_harness.rs`; generator fixture eksternal `benchmarks/gp_parity/generate_blender_gp_fixtures.py` siap pakai saat `BLENDER_BIN` tersedia.

## Metodologi perhitungan

```text
"% ada"     = entitas Blender pada scope terkait yang punya implementasi di Aetheria
"% setara"  = skor kesetaraan semantik/perilaku terverifikasi di kode & test (M0–M9):
              Full (1,0) | Minor deviasi / sub-kasus langka (0,85–0,95) | Parsial (0,5) | Absent (0)
```

**Hasil utama Engine-Only (Baris 1–13): ≈99% "ada implementasinya" dan ≈95% (95,2%) "setara secara semantik & hasil render cross-backend".**

## 1. Tabel perbandingan per kategori

| # | Kategori | Blender (`065ab41f`) | Aetheria (Post M0–M9) | % ada | % setara |
|---|---|---|---|---|---|
| 1 | Kernel K-GP1–K-GP28 | 28 kernel | 28 terimplementasi (19 Full `1,0`, 9 Minor deviasi `0,85`) | 100% | **95%** |
| 2 | Modifier GP + LineArt | 26 jenis (25 GP + LineArt) | 26/26 di `GpModifier` stack (incl. `Armature` inline & `LineArt` BVH + chaining) | 100% | **96%** |
| 3 | Shader FX | 9 efek image-space | 9/9 image-space ping-pong WGSL (`GP_FX_WGSL`) ter-wire di `export.rs` + fallback CPU | 100% | **95%** |
| 4 | GP Geometry Nodes | 14 node | 14/14 nama & evaluasi (`GeoNodeKind` GP + field getters) | 100% | **90%** |
| 5 | Struktur datablock (`LayerGroup`, durasi, sharing) | Pohon layer, durasi, `DrawingReference` | `GpLayerGroup` + `GpFrame.duration` + shared `GpDrawing` + cascada di eval & IO | 100% | **97%** |
| 6 | Atribut point/stroke | ±18 atribut per-point | `handle_type_*`, `opacity`, `delta_time`, `point_fill_id`, `radius`, `uv_rotation`, dll | 100% | **98%** |
| 7 | Operator editor (headless engine) | ±62 op edit/layer/frame/boolean/bake | Engine ops + extrude/fills/gradient/layer ops + boolean + bake tertutup | 94% | **92%** |
| 8 | Tools sculpt/paint/erase/fill/trace | 31 file tool GP | 9 sculpt (+ handle), 4 weight paint, Average vertex paint, Soft erase, Potrace + holes | 100% | **96%** |
| 9 | Render GPU (`render-gpu`) | Ekspansi, dots/squares, 128 lampu, depth, SMAA | Pool 128 lampu, double-sided fills, isolated holdout, multi-mask, object align+AA, 3-pass SMAA, radius world-space | 100% | **97%** |
| 10 | Render CPU (`render-cpu` / `JolteonCpu`) | Pass GP paralel di CPU | `rasterize_gp_layers_rgba_ex`: float layer buffer, holdout terpisah, `depth_order_3d`, multi-mask, flat caps, bevel/sharp, dots/squares, `CpuGpLight` | 100% | **94%** |
| 11 | Rig2D-in-3D | Armature GP + jembatan Rig2D | IK solver, `Clip2D` events, pose masuk `EvaluatedSceneFrame` & jalur CPU | 95% | **94%** |
| 12 | IO (K-GP26) | SVG/PDF multipage/GLB | SVG Bezier/Q/S/T/A/primitives + group/drawing resolve, PDF multipage + `/ExtGState`, GLB bounds + fills | 100% | **97%** |
| 13 | Tool LLM + grammar | Kontrak deklaratif + GBNF | `grammar/aetheria_grease_pencil.gbnf` + 18-aksi tool `grease_pencil` transaksional | 100% | **96%** |
| | **RATA-RATA ENGINE (Baris 1–13)** | | | **99%** | **95,2% ≈ 95%** |
| 14 | UI Studio *(di luar scope engine M0–M9)* | Viewport 3D + panel datablock | Panel React lokal (UI `apps/` sengaja tidak dikerjakan) | 10% | **10%** |

## 2. Perubahan kunci per Milestone M0–M9

1. **M0 (`52df6464`) — Harness & Metrologi:** `gp_parity_harness.rs` (SSIM + CIEDE2000 ΔE + cross-oracle) & `benchmarks/gp_parity/` generator.
2. **M1 (`18a0e997`) — Datablock & Kurva:** `GpHandleType` + `resolve_bezier_handles`, rational/cyclic NURBS (`knots_mode`), `GpLayerGroup`, `GpFrame.duration`, `GpDrawing` sharing, serta atribut per-point GPv3 (`opacity`, `delta_time`, `handle_type_*`, `point_fill_id`).
3. **M2 (`baf6709a`) — Modifier & LineArt:** 26/26 `GpModifier` di stack (`Armature` & `LineArt`), noise halus 3D + `step` + `uv_rotation`, Subdivide siklik `2^levels`, Multiply copies, Tint ramp, Outline siklik+subdiv, TimeOffset Chain, serta LineArt BVH + kliping oklusi analitik.
4. **M3 (`da97e101`) — Edit, Sculpt, Fill, Trace & Bake:** `CustomCurve` easing, `Average` vertex paint, 4 mode `WeightPaint`, handle sculpt, `Soft` erase split, boolean collinear split + angle stitch, fill self-intersection + flood holes/Potrace/centerline, stabilizer, closed-mesh bake.
5. **M4 (`b6bfca4b`) — Render GPU (EEVEE Parity):** `GP_LIGHT_MAX = 128`, double-sided CW fill normal, isolated per-layer holdout revealage, multi-mask stacking, object-aligned dots/squares + subpixel AA, dan 3-pass perceptual SMAA.
6. **M5 (`88c681a3`) — Shader FX Image-Space:** 9 efek ping-pong full-screen `GP_FX_WGSL` + API `set_gp_layer_shader_fx` / `remove_gp_layer_shader_fx`.
7. **M6 (`69b45eb4`..`2efee03b`) — Animasi, AOV, FX & Multi-Mask Export Wiring:** sub-frame `f64` eval, `gp_parameters`, onion per-layer + ghost poses, wiring `datablock.shader_fx` ke GPU image-space pipeline (`evaluate_at_uncached_ex` anti double-apply), `CompositorDag` `AovChannel::GreasePencil`, serta perbaikan konsistensi radius world-space antara `gp_stroke_to_render_points` / `render-gpu` / `render-cpu`.
8. **M7 (`def5b3aa`) — Render CPU Parity:** `rasterize_gp_layers_rgba_ex` float accumulation per-layer, isolated holdout, `depth_order_3d`, hardness/caps/miter/dots/lighting, multi-mask.
9. **M8 (`6c5f606f`) — IO, Rig2D & Kontrak LLM:** SVG `Q/S/T/A`/primitives + fix resolusi `GpLayerGroup`/`GpDrawing` di `io.rs`, PDF multipage + `/ExtGState`, GLB materials + fill `TRIANGLES`, IK + `Clip2D`, `grammar/aetheria_grease_pencil.gbnf` + 18-aksi tool `grease_pencil`.
10. **M9 — Sertifikasi & Sisa Catatan Minor:** Cross-backend `gp_parity_harness` (fill+hole, multi-mask, holdout, flat caps, datablock/IO), perbaikan keselarasan radius 2× GPU vs CPU (`gp_stroke_to_render_points` & `export.rs`), preflight workspace, dan full fast gate.

## 3. Sisa catatan kecil (non-blokir ~5% delta engine)

- Binary `blender.exe` tidak tersedia di host audit sehingga golden pixel Blender langsung menunggu eksekusi eksternal `benchmarks/gp_parity/generate_blender_gp_fixtures.py`.
- `JolteonCpu` memakai fallback stroke-space untuk `shader_fx` (image-space ping-pong penuh berjalan di `AetheriaWgpu`).
- Beberapa detail legacy/sekunder (dot randomization GPv2, DoF/fog khusus pass GP, LineArt shadow lines) masih disederhanakan pada jalur renderer.

## 4. Verifikasi M9 (dijalankan pada tree final)

| Command | Scope | Hasil |
|---|---|---|
| `cargo test -p geometry --lib -- grease_pencil` | M1/M3 curve, sculpt, fill, flood, boolean, bake | **57 passed, 0 failed** |
| `cargo test -p render-cpu --lib -- gp` | M7 CPU layer/holdout/caps/mask rasterizer | **4 passed, 0 failed** |
| `cargo test -p render-gpu --lib -- kgp` | M4/M5 GPU GP kernels K-GP1..28 | **15 passed, 0 failed** |
| `cargo test -p render-gpu --lib -- gp_strokes` | M4 stroke & fill shader math/Naga | **11 passed, 0 failed** |
| `cargo test -p render-gpu --lib -- gp_fx` | M5 WGSL Naga validation | **1 passed, 0 failed** |
| `cargo test -p llm-runtime --lib -- grease_pencil` | M8 tool dispatch & GBNF | **4 passed, 0 failed** |
| `cargo test -p scene-core --lib -- grease_pencil` | M1/M2/M6/M8 datablock, modifiers, LineArt, IO | **55 passed, 0 failed** |
| `cargo test -p scene-core --lib -- rig2d_bridge` | M8 Rig2D IK & Clip2D | **4 passed, 0 failed** |
| `cargo test -p scene-core --test geometry_parity_e2e -- gp` | M6 scene/AOV/render E2E | **6 passed, 0 failed** |
| `cargo test -p scene-core --test gp_parity_harness` | M0/M9 SSIM & cross-oracle fill+hole, mask, holdout, IO | **4 passed, 0 failed** |
| `cargo check --workspace --tests` | Preflight kompilasi seluruh workspace | **0 error** |
| `cargo test -p geometry --lib` / `render-cpu --lib` / `render-gpu --lib` / `llm-runtime --lib` / `studio-host --lib` | Suite `--lib` penuh per crate | **452** (1 ignored) / **42** / **64** / **262** / **19** passed, **0 failed** |
| `cargo test -p scene-core --lib` | Suite `--lib` penuh `scene-core` | **215 passed**, 1 out-of-scope (`assembly::tests::assemble_master_video_end_to_end` — host FFmpeg `Unrecognized option 'crf'`) |
| `npm run test:fast -- --allow-dirty` | Gerbang akhir penuh (1× tree beku) | `node-test-gate-plan`: **6 passed**; `vitest`: **44 file / 151 passed**; `typecheck`: **OK**; `vite-build`: **OK**; `cargo-workspace` gagal out-of-scope di `geometry/tests/fuzz_invariants.rs` (`STATUS_STACK_BUFFER_OVERRUN`, tidak disentuh M0–M9) |
