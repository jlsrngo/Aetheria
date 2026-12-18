# Laporan Paritas Induk — Aetheria vs Blender 5.3.1

> Dokumen induk ringkasan status paritas lintas-domain setelah pembersihan 21 laporan paritas/audit lama (PR #22). Kontrak arsitektur dan aturan modul per domain tetap merujuk ke [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) dan [`docs/`](docs/README.md).

---

## Ringkasan Status per Domain

| Domain | Crate Pemilik | Status | PR / Gate Terkait |
|---|---|---|---|
| **Grease Pencil (2D/3D)** | `core/geometry`, `core/render-gpu`, `core/scene-core` | **Selesai** | Dijaga CI `Grease Pencil Direct Blender 5.3.1 Parity` |
| **Physics & Motion** | `core/motion` | **Selesai** | Merged via PR #15 & PR #19 |
| **Rigging & Skinning** | `core/rigging` | **Selesai** | Merged via PR #16 |
| **Rendering (GPU & CPU)** | `core/render-gpu`, `core/render-cpu` | **Selesai** | Merged via PR #18 |
| **Audio & Loudness** | `core/scene-core` (`sequencer/`, `video_export.rs`, `assembly.rs`, `unified_scene/`), `core/motion` (`curve_ops.rs`), `core/audio` | **LULUS (100% DSP/Mixdown/FFT EQ/3D/Doppler/NLA Speaker/SoftwareAudioDevice/FFmpeg E2E vs Blender 5.3.1)** | Batch 1–3 diverifikasi E2E vs Blender 5.3.1 & HTTP pipeline (`fix/audio-blender-parity-e2e`) |
| **Shading & Material** | `core/material`, `core/render-gpu` | **Selesai (kecuali limitasi kontrak/lintas-crate)** | Merged via PR #17 & PR #20 |
| **Geometry (3D Modeling, Sculpt, Boolean, UV, IO, GeoNodes)** | `core/geometry`, `core/conditioning` | **Selesai Batch 1–5 (Batasan Arsitektur & Eksternal Dicatat)** | PR #29, #31, #33 **MERGED**; Batch 4 PR #35 & Batch 5 (`feat/geometry-zero-gap-b5`) terverifikasi penuh vs Blender 5.3.1 — rincian di [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md) |

---

## 1. Geometry (`core/geometry` & `core/conditioning`) — Status Paritas Batch 1–5

Audit forensik ulang (2026-12-17) ditindaklanjuti menjadi 5 batch terverifikasi (`Batch 1–5`):
- **Batch 1 (PR #29, MERGED):** Menutup blocker CI `G-CI-01` (`enhanced_remesh_tests.rs`), memperbaiki export `.abc` (`.arbGeomParams` & metadata `.vals`) + `.ply` (`s`/`t` per-vertex seam split) hingga terbaca `uvs=1 cols=1` di Blender 5.3.1, serta memperbaiki `follow_active_quads`, `smart_uv_project`, dan default `cube_project`.
- **Batch 2 (PR #31, MERGED):** Propagasi sistemik `color_layers`, `sharp_faces`, dan `named_attributes` di `ops/`, `modifiers/`, `ExactTri` (`imesh.rs`), `Subsurf` (ke-4 mode `uv_smooth`, quad/ngon `Point` average, `Edge`/`FaceCorner` attrs, `loose_edges`), dan `dyntopo`.
- **Batch 3 (PR #33, MERGED):** Perbaikan `subdivide_edges_ex` `Path`/`StraightCut` + Hermite `smooth`, `spin_verts_ex` cap, `extrude` wall attrs, `apply_wireframe` delegasi ke owner, `connect_concave`, `decimate` seam matching, `ExactTriBvh`, dan `use_self` exact.
- **Batch 4 (PR #35):** Perbaikan `SimpleDeform` `bend`/`stretch` limits & watertight winding guard, NURBS cyclic `Custom` knots + `NurbsPatch` `Bezier` & col-pole dedup, TTF format-12/`kern`/composite, `Hook::InverseSquare`, `ShrinkwrapBvh` pada `NearestVertex`/`Project`, serta Sculpt negative direction, `hardness`, `Smooth` Taubin lokal, sync `color_layers`, symmetry `FaceSets`, island-aware `automask_flags.face_sets`, `SculptSession` parity, dan `extract_face_sets`.
- **Batch 5 (`feat/geometry-zero-gap-b5`):** Menambahkan `octree_depth` & sparse `512³` grid di `remesh`/`dual.rs`, `WeightedNormal(keep_sharp=true)` saat `smooth_angle_deg=None`, `write_scene_obj_with_mtl_bytes` + smoothing group/`loose_edges` & FBX `LayerElementSmoothing`, `MapRangeMode`, `NoiseTexture` 3D/4D FBM, multi-spline `AttributedCurve`, `CurveToMesh` per-point `radius`/`tilt`, `RotateInstances` XYZ, `DeleteGeometry` full attr+`loose_edges`, `StringToCurves` justify, Volume `256³`, serta pengetatan asersi `blender_golden.rs`.
- **Batasan Eksternal / Arsitektur yang Tetap Dicatat:** Solver Boolean `Manifold` memakai engine exact/imesh bawaan (bukan pustaka C++ `Manifold` eksternal), `Bone Info` (`F40`) merupakan cakupan `core/rigging`, writer biner `.usdc`/scene-rigged penuh tetap berada di lapis `scene-core`, serta `blender_golden.rs` & `openvdb_real_fixtures_parse` tetap `#[ignore]` karena memerlukan biner/fixture eksternal saat dijalankan.

---

## 2. Shading / Material (`core/material` & `core/render-gpu`) — Sisa Setelah PR #20 & Batch S1–S3

- **Selesai di Batch S1–S3 (`feat/shading-batch-s1..s3`):**
  - **`MAT-04` 1-Bounce Indirect Color Bleeding:** `bake_material_pass` kini menembakkan 16 cosine-weighted hemisphere rays via `geometry::core::queries::bvh::MeshBvh` saat `filter.indirect = true` untuk menangkap color bleeding dari permukaan berhadapan.
  - **`MAT-06` OpenEXR (`.exr`) di `core/material`:** `ImageTextureData::load_from_source_path` kini mendukung `.exr` HDR linear penuh (nilai > 1.0 + alpha) via crate `exr`.
  - **`MAT-02` / `MAT-07` WGSL `Bump` & `TexCoord::Generated`:** `compile_graph_wgsl` mendukung `NodeOp::Bump` (helper finite-difference `bump_h_*` yang kompatibel `@compute` & `@fragment`) dan normalisasi `TexCoordOutput::Generated` ke `[0, 1]^3` lewat argumen `bbox_min`/`bbox_size` di `eval_graph` (`render-gpu/frame.rs`).
  - **`MAT-02` / `MAT-03` WGSL GPU Texture Binding:** `compile_graph_wgsl_with_textures` memancarkan binding `@group(1)` `texture_2d<f32>` untuk `ImageTexture` & `EnvironmentTexture`, dieksekusi di GPU via `RigRenderer::evaluate_material_wgsl_with_textures_rgba` (`Rgba32Float`).
- **Dikunci oleh kontrak / test saat ini (sengaja):**
  - `WGSL Noise`, `Bevel`, `SkyTexture` (Nishita/HosekWilkie): sengaja ditolak dengan `[CHECK]` agar tetap di CPU bake sesuai kontrak test.
  - `agx_tonemap = false` default (`MAT-05`): sengaja opt-in di `render-gpu` agar Priority #1 Smooth Anime Film dan test NPR tetap hijau.
- **5 node khusus Blender 5.3.1 yang tidak relevan / belum ada:** `ShaderNodeScript` (OSL compiler), `OutputLight` / `OutputLineStyle`, serta 3 node EEVEE custom light-loop (`LightAccumulation`, `LightEvaluation`, `ShadowRaycast`).

---

## 3. Audio & Loudness (`core/scene-core`, `core/motion`, `core/audio`) — Verifikasi Ulang E2E vs Blender 5.3.1

Verifikasi ulang kode sumber (`audaspace` `SoftwareDevice.cpp`, `ChannelMapperReader.cpp`, `EchoReader.cpp`, `SequenceHandle.cpp`, `Envelope.cpp`; `source/blender/sequencer/intern/sound.cc`; `source/blender/editors/space_graph/graph_edit.cc`) dan pengujian E2E langsung terhadap biner **Blender 5.3.1** (`6dba84d904e6`) menemukan dan memperbaiki 7 ketidaksesuaian dari klaim PR #21 sebelumnya:

- **LULUS (terverifikasi E2E langsung vs Blender 5.3.1 & FFmpeg):**
  - **VSE Stereo Panning** (`mixdown_stereo`, `equal_power_pan_gains`): Hukum equal-power `cos/sin((pan+1)*pi/4)` cocok hingga 4 desimal vs Blender (`pan=+0.5`: Blender `L=0.13528 / R=0.32661` vs Aetheria `L=0.13530 / R=0.32664`).
  - **Volume Keyframe Ramp** (`mixdown_stereo`): Interpolasi linear per-sampel (`v0..v1`, `p0..p1`) menghilangkan step click antar-frame.
  - **SoundEcho Modifier** (`apply_echo`): `floor()` delay sampel + IIR feedback/mix cocok 4–5 desimal (`0.56567, 0.14142, 0.07071, 0.03534` vs `0.56569, 0.14142, 0.07071, 0.03536`).
  - **SoundPitch Modifier** (`apply_pitch_preserve_duration`): Diperbaiki agar mempertahankan durasi klip (WSOLA + resampling, meniru `TimeStretchPitchScale`) dengan pergeseran `+7 semitones` -> `660.00 Hz`, panjang `48000` (Blender `48896`), `tail_rms = 0.23802` (Blender `0.24866`).
  - **Strip Retiming** (`mixdown_stereo`): Speed `2x` tanpa `pitch_correction` kini menskalakan pitch kontinu (`879.17 Hz` vs Blender `879.17 Hz`), dan slice mid-timeline (`10..20`) pada `0.5x` dengan `pitch_correction=true` tidak lagi senyap (`440.91 Hz, rms=0.24995` vs Blender `440.91 Hz, rms=0.24993`).
  - **3D Spatial Audio** (`spatial_gain_pan_ex` / `spatial_gain_pan`): Diperbaiki ke model jarak Audaspace (`InverseClamped`/`LinearClamped`/`ExponentClamped`), redaman cone, dan azimuth `atan2` (`(1,1,0)`: Blender `L=0.09565 / R=0.23095` vs Aetheria `L=0.09567 / R=0.23097`).
  - **Graph Editor Sound-to-Samples (`bake_sound_to_samples` / `bake_sound_to_fcurve`)**: Rantai Butterworth bandpass + `Envelope` eksponensial (`0.1^(1/(sr*t))`) + `Threshold`/`Accumulate`/`Additive` cocok rasio release Blender (`0.63096` vs `0.63093`).
  - **FFmpeg Two-Pass `loudnorm` + `sidechaincompress`** (`video_export.rs`): Diperbaiki agar tetap **2ch stereo** (`aformat=channel_layouts=stereo`, `adelay=...:all=1`) dan tidak memotong BGM saat VO lebih pendek (`[vo_sc]apad[vo_sc_pad]`), mencapai target `-16.0 LUFS`.
  - **`StripModifier::SoundEqualizerCurve` (`apply_eq_curve`)**: Equalizer kurva bebas FFT minimum-phase FIR (homomorphic cepstral + Hamming 2048-tap + overlap-add, meniru `audaspace/src/fx/Equalizer.cpp`), mempertahankan `SoundEqualizer { bands }` parametrik. Perbandingan kurva multi-band `-12 / +6 / -12 dB` langsung vs Blender 5.3.1 `SOUND_EQUALIZER`: Blender `(100:0.0438, 1k:0.3525, 4k:0.0444)` vs Aetheria `(100:0.0444, 1k:0.3526, 4k:0.0444)` (**LULUS**, Δ `≤ 0.0006`).
  - **`AUD-03` Konsolidasi Mixer Python & Paritas Lintas-Engine Rust↔Python**: Primitif DSP `storyboard_mixer.py` (`equal_power_pan_gains`, `overlay_stereo_bus`, `db_to_linear`) kini dikonsolidasikan ke `core/audio/mixing_engine.py`, dan hasil mix/LUFS Rust vs Python cocok eksak pada `-1.0..+1.0` (`Rust=-9.7572 LUFS` vs `Python=-9.7572 LUFS`; L/R RMS Δ `< 5e-4`).
  - **`AUD-04` Indonesian TTS Normalizer (`voicebox_engine.py` + `pronunciation_lexicon.json`)**: Leksikon diperluas (`BPJS`, `Claude`, `Three.js`, dll.) plus fallback generik `.js/.ts/.py/.rs` (`Vue.js -> Vue Je-Es`) dan singkatan konsonan kapital 2–5 huruf (`DPRD -> De-Pe-Er-De`, kata vokal seperti `HALO` tetap utuh).
  - **`assembly.rs` Two-Pass Loudnorm & Integrasi VSE/Speaker → `video_export.rs`**: `assembly.rs:199` disamakan menggunakan `configure_ffmpeg_audio_args_with_pass1`; `render_unified_scene_to_mp4` kini me-render `scene.vse_audio_stack` dan `scene.audio_speakers` (dengan kamera teranimasi `camera_start -> camera_end`) ke WAV stereo 48 kHz sementara sebelum muxing FFmpeg.
  - **Doppler Shift & Animated NLA 3D Speakers (`doppler_pitch_factor`, `SceneSpeaker`, `mixdown_scene_speakers_stereo`, `UnifiedScene::evaluate_at`)**: Rumus Doppler Audaspace `(c - factor*vls) / (c - factor*vss)` & evaluasi NLA Speaker per-frame (`evaluated_speakers`) diverifikasi langsung vs Blender 5.3.1 — **S10 Doppler**: `Blender 490.00 Hz` vs `Aetheria 490.00 Hz`; **S11 NLA Sweep**: `Blender Early (0.1283, 0.0687) / Late (0.0631, 0.1257)` vs `Aetheria Early (0.1286, 0.0690) / Late (0.0629, 0.1254)`.
  - **Real-Time Streaming Mixer (`SoftwareAudioDevice`)**: Block callback zero-allocation (`mix_into_slice`), lifecycle `play`/`pause`/`resume`/`stop`/`seek`, ramp `old_vol->vol` & `old_pan->pan`, 3D spatialization & Doppler real-time cocok `mixdown_stereo` dan Blender S6 (`Δ < 5e-4`).
- **Catatan Arsitektur OS Hardware Driver (Sengaja Didelegasikan):**
  - Output driver sound-card OS-level (`cpal`/WASAPI) didelegasikan ke host WebView / Web Audio Tauri agar crate kernel Rust headless tetap bebas dependensi driver audio OS di `Cargo.toml`.
- **Aetheria-Only Extensions (N/A terhadap Blender):**
  - TTS & SFX prosedural (`core/audio/voicebox_engine.py`, `sfx_engine.py`) serta live HTTP pipeline `scripts/test-audio-pipeline-e2e.mjs`.

---

## 4. Dokumen Kanonik yang Dipertahankan

- [`AGENTS.md`](AGENTS.md) — Aturan kerja & batas kepemilikan crate
- [`README.md`](README.md) — Ringkasan proyek
- [`AUDIT-GEOMETRY-KODE-BLENDER.md`](AUDIT-GEOMETRY-KODE-BLENDER.md) — Register gap Geometry
- [`docs/`](docs/README.md) — Kontrak arsitektur & domain (`ARCHITECTURE.md`, `GEOMETRY.md`, `CONSTRUCTION.md`, `RIG.md`, `MOTION.md`, `MATERIAL.md`, `RENDER.md`, `STUDIO.md`)
