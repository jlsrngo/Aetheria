# Laporan Status Paritas Blender — Rendering (Section 7)

Tanggal mulai: 2026-12-12 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen spesifikasi: `DOKUMENTASI-RENDERING-CYCLES-EEVEE-SETARA-BLENDER.md` (Bagian II.6,
kernel K-REN1–K-REN24). Indeks domain: `LAPORAN-STATUS-PARITAS.md`.

Owner: `core/render-cpu` (Jolteon CPU oracle) + `core/render-gpu` (wgpu, pure leaf —
tetap 0 dependency domain) + bridge `core/scene-core/src/bridges/jolteon_bridge.rs`.

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| K-REN1 (Fase A, sebagian) | Borgol bridge dilepas: resolusi/SPP kini divalidasi `[CHECK]` (maks 16384px/256MP/8192 SPP, bukan clamp diam 1024/64); `DirectJolteonPart.lobes` meneruskan OpenPBR penuh (coat/transmission/SSS/fuzz/anisotropy/thin-film); `OfflineRenderOptions` + `render_parts_direct_offline_cpu_ex` meneruskan lights fisik, DoF kamera, denoise/seed/adaptive/bounces/tonemap/exposure, border & time-limit; `RenderConfig.border/time_limit_s` dihormati loop Path (tile+band) dan di-crop pasca-buffer untuk semua engine; cabang JolteonCpu di export meneruskan Sun dari `light_dir` + DoF dari `frame.camera_params` (K-MOT10) | push ini |

| K-REN8 (CPU, sebagian) | `CameraProjection::Panoramic` 7 mode (Equirectangular, Fisheye Equidistant/Equisolid/Polynomial, Mirrorball, CentralCylindrical, EquiangularCubemapFace) di `render-cpu` IR + `panorama_direction`/`project_point` invers (equirect+equidistant eksak), `StereoMode` (OffAxis/Parallel/ToeIn/Spherical→ToeIn) via `Camera::stereo_pair`; raygen Path + preview/realtime memakai panoramik; preview world→screen tetap aproksimasi perspektif (terdokumentasi di kode). GPU `Camera3D` panoramik menyusul di K-REN10 | push ini |

| K-REN21 (CPU, sebagian) | `OcioSettings` + `ViewTransform` (AgX/Filmic/FilmicLog/KhronosPbrNeutral/Standard/FalseColor/Raw) + `apply_display_transform` (exposure → white-balance Kelvin/tint via `kelvin_to_rgb` → use-curves → view → gamma) di `ocio.rs`; `RenderConfig` membawa kelvin/tint/gamma/false-color (Copy-safe) dan resolve CPU memakai jalur OCIO hanya bila non-netral (default identik legacy); GPU LUT parity menyusul (rumus CPU = otoritas) | push ini |

| K-REN4 (parsial) | `CyclesSampling` diperluas: batas bounce per-tipe (Diffuse/Glossy/Transmission/Volume/Transparent max+min, 0=unlimited) + `filter_glossy_threshold` + threshold sampling lampu + bidang Fast-GI AO; trace menghitung bounce per kelas (klasifikasi dari `SurfacePoint`/opacity material + event volume) dan menghentikan path saat limit terlampaui; filter-glossy memakai floor eksplisit; loader glTF membaca field baru dari extras `jolteon_cycles`. Belum: MNEE manifold caustics (tetap photon-map `CausticMap`), evaluasi Fast-GI AO di integrator | push ini |

| K-REN6 (parsial) | 4 phase functions volume: HG (lama) + Rayleigh + Draine + Fournier-Forand (formula `volume_util.h` pin, sampling Draine/FF via inversi CDF numerik 256-bin — distribusi sama dengan solver Blender) terpasang di `WorldVolume.eval_phase/sample_phase` dan dipakai trace (NEE + scatter) & realtime; kontrol langkah grid `step_rate/max_steps` di `VolumeGridBox.march_steps` dipakai raymarcher. Belum: VolumeStack bertingkat (grid tetap daftar datar), SSS Random-Walk Skin & Principled Hair Huang (tetap di `bsdf.rs` lama), null-scattering/equiangular MIS khusus VDB | push ini |

| K-REN9 (parsial) | Registry 61 `PassType` Blender (nama/kategori/komponen dari pin) + `PassSelection` (alpha-threshold, show-active-pixels, cryptomatte depth) di `cpu/post/passes.rs`; `RenderBuffers` + pass data `mist/position/uv/material_id` diisi loop Path dari `primary_info` diperluas (pos/uv/mat-idx), mist dari config range/falloff; writer EXR kini memuat channel `Mist/Position.XYZ/UV.UV` (urutan alfabetis spec) di samping RGBA/albedo/normal/Z/CryptoObject. Belum: Direct/Indirect/Color light-pass splits, motion-vector pass, custom AOV, lightgroup passes, codec EXR lain (tetap uncompressed), pixel filters | push ini |

| K-REN7 (parsial) | Struktur visibilitas/linking: `ray_visibility` 6 flag + `SceneObject.ray_visibility/holdout/shadow_catcher_approximate/receiver_lights/blocker_lights` + predikat `ray_visible/accepts_light/blocks_light`; penegakan: holdout memotong alpha primer di trace, receiver linking mengecualikan lampu dari RIS NEE permukaan. Belum: penegakan ray-visibility per-tipe di integrator (butuh filter interseksi — BVH saat ini tanpa exclusion), shadow-linking di shadow rays (butuh threading konteks receiver), lightgroups, shadow-terminator offset, micro-displacement | push ini |

| K-REN3 (parsial) | Field guiding permukaan: grid spasial 4³ sel × distribusi arah okthedral 8×16 (`cpu/path/guiding.rs`) dengan area solid-angle bin sejati (Jacobian numerik; pdf ternormalisasi terverifikasi integral bola), cosine-weighted sample merging, mixture-pdf; config `guiding_enabled/weight` di `RenderConfig`. Belum: sampling arah bounce memakai field di integrator (tanpa perubahan bias saat ini) | `c33fbe9` |
| K-REN5 (parsial) | `DenoiseSettings` (prefilter None/Fast/Accurate, quality Fast/Balanced/High → mode efektif, upscale factor, start_sample) di `RenderConfig`; `denoise_atrous_with_settings` menghormati start-sample, memetakan quality, menjalankan prefilter 0/1/2 pass pada jalur OIDN-quality, dan round-trip downscale→denoise→bilinear-upscale untuk upscale>1. Belum: runtime OIDN/OptiX/DLSS native (fallback pure-Rust tetap), specular-albedo aux pass khusus | push ini |

| K-REN18 (GPU, sebagian) | Physical bokeh DoF di `render-gpu`: settings `dof_fstop/focal_mm/focus_distance_m/blades/rotation/ratio` (serde-default, validasi), uniform `dof_extra` baru, CoC fisik thin-lens `aperture_r·|1/focus−1/dist|·focal_px` dari jarak-dunia hasil rekonstruksi, gather 2-ring dengan shaping poligon blade + rasio anamorfik; jalur legacy normalized-Z dipertahankan saat f-stop=0. Terverifikasi render: f/1.4 lebih blur dari f/16 (gradien tepi). Belum: overscan, jittered-DoF temporal, HQ slight-focus scatter terpisah | push ini |

| K-REN20 (GPU, sebagian) | Readback pass EEVEE: `RigRenderer::readback_gbuffer_passes` → `GpuPassBuffers` (normal view-space, albedo, object-id, normalized-Z + `scene_rad`) dari tekstur G-buffer SSAA (downsample 2×2, decode f16 sendiri, staging buffer per tekstur); tekstur normal/albedo/object-id kini `COPY_SRC`. Terverifikasi render sphere: pid/k normal/albedo/Z valid di tengah, background 0 di sudut. Belum: mist terhitung di GPU (turunan CPU dari Z tersedia), pass Direct/Indirect split & Cryptomatte multi-rank dari EEVEE, custom AOV | push ini |

| K-REN15 (GPU, sebagian) | Froxel-style frustum march: `GpuVolumeSettings.steps/exponential_steps/start_distance` (validasi 1..=64) + uniform `froxel_extra`; shader §3b kini march dengan distribusi eksponensial opsional (langkah rapat dekat kamera, `march_offset` CPU mirror teruji) dan range start kustom, tetap dengan shadow-map god-ray sampling per langkah. Belum: grid froxel 3D persisten dengan injeksi cahaya 3D & VDB heterogen di GPU (march tetap per-pixel dari kamera) | push ini |

| K-REN17 (GPU, sebagian) | TAA: Halton(2,3) jitter proyeksi per-frame (`halton_jitter` teruji) + tekstur history (copy-back tiap frame) + blend display-referred dengan clamp tetangga lunak di resolve; settings `taa_enabled/taa_blend`. Belum: velocity buffer per-objek/deformasi (motion blur tetap kamera-only) | `1b0abac` |
| K-REN16 (GPU, sebagian) | Separable screen-space SSS di resolve (blur edge-stopping depth+normal, radius ∝ kedalaman), settings `sss_strength/sss_radius`; terverifikasi bleed terminator pada sphere. Belum: profil Christensen-Burley transmission terpisah, separate-albedo penuh | `ee25414` |
| K-REN12 (GPU, sebagian) | Area lights GPU: kind Rect/Disk pada `GpuExtraLight` (+size/up/temperature Kelvin dengan `kelvin_gains` relatif 6500 K), evaluasi solid-angle difus (rect via Van Oosterom 2-triangle, disk via proyeksi) di toon shader, `direct_light_clamp` per-lampu; shadow VP area memakai jalur spot. Belum: LTC specular terfit, clustered culling, IES GPU, light-linking GPU | push ini |

| K-REN13 (GPU, sebagian) | SSR kini memakai `ssr_thickness_m`/`ssr_max_distance_m` settings (sebelumnya hard-coded 0.28/4.5) lewat slot `sss_extra.z/w`; SSGI horizon memakai `fast_gi_rings` 1..=4 (uniform `ssgi_extra`, normalisasi tap mengikuti jumlah ring). Terverifikasi render: thickness & rings mengubah output. Belum: Hi-Z pyramid trace, ray-denoiser khusus, rough refraction/thickness amend | push ini |

| K-REN14 (GPU, sebagian) | Multi sphere probes: `SphereProbeDesc` (maks 4, validasi) + `NprV3Settings.sphere_probes`; uniform `probe_vol_meta/probe_points/probe_coeffs` pada `GbFrameUniform`; shader memadukan SH9 antar-probe dengan falloff radius (fallback probe terdekat di luar semua radius) menggantikan probe tunggal bila terisi. Terverifikasi render: probe hangat/kekananan mewarnai sisi sphere secara berbeda. Belum: irradiance volume grid 3D/surfel baking multi-bounce, cubemap reflection probes, lookdev spheres di UI | push ini |

| K-REN19 (GPU, sebagian) | Gaussian splats: `pipeline/gsplat.rs` (data 64B tervalidasi, WGSL billboard spherikal + falloff Gaussian), state di `GbufferPipeline` (pipeline+uniform+storage sets per-key), digambar di atas frame resolve NprV3 (alpha blend, urutan key); API `RigRenderer.upload_splats/remove_splats/splat_count`; terverifikasi render (splat merah mewarnai tengah frame; removal mengembalikan frame baseline persis). Belum: kurva rambut/pointcloud/volume raster native, ShaderToRGB graph GPU, rotasi/covariance anisotropik splat (data dibawa, evaluasi v1 spherikal), depth-test splat vs G-buffer | push ini |

| K-REN23 (sebagian) | Kontrak render headless: selector `engine` (`eevee_gpu`/`cycles_cpu`/`cycles_gpu`→`[CHECK]` eksplisit sampai K-REN2) + field produksi (spp tak lagi di-clamp 32 di registry, denoise/seed/adaptive/max-bounces/time-limit/border/tonemap/exposure) mengalir tool LLM (`render_video` + `rig_studio.unified_render_video`) → `RegisteredVideoExportParams` → `OfflineRenderOptions` → cabang JolteonCpu (termasuk jalur sequenced via varian `_ex`, API lama dipertahankan); skema tool diperbarui + test resolusi engine | push ini |

| K-REN22 (sebagian) | Format output produksi di `encode.rs`: PNG 16-bit streaming (`StreamPngEncoder::new_16`/`write_row_16`, generalised bpp) + decoder PNG kini menerima RGBA16, `encode_png_rgba16`; writer TIFF baseline little-endian tak terkompresi (`encode_tiff_rgba` 8/16-bit, single strip, IFD terverifikasi di test). Terverifikasi roundtrip PNG16 bit-identik + layout TIFF. Belum: DPX/Cineon/WebP/AVIF, codec EXR (ZIP/PIZ/DWAA...), sistem Multi-ViewLayer | push ini |

| K-REN19 (kurva/pointcloud) | Pipeline kurva rambut: segmen sebagai quad silindris camera-facing (`pipeline/curves.rs`, side vector dari cross(axis, view-dir) agar segmen sejajar-kanan tetap terlihat), profil melintang lembut, API `upload_curves/remove_curves/curve_count` + `polyline_segments` builder; point cloud via jalur splat (`upload_point_cloud`). Digambar di atas frame resolve NprV3. Belum: volume/GP raster native, ShaderToRGB graph, depth-test kurva/splat vs G-buffer | push ini |

| K-REN24 (sebagian) | Viewport Shading switcher di Studio: kontrol Solid/Preview/Rendered di panel karakter terhubung ke `render_profile` pada build + frame render bridge (`parse_render_profile` dengan alias solid/preview/rendered, diterapkan ke `UnifiedScene.render_profile`); spp preview tak lagi di-clamp 32. Belum: mode Wireframe/Workbench (pipeline polygon-line), Material Preview lookdev spheres, Render Slots A/B + pass/AOV viewer, tile HUD | push ini |

| K-REN2 (GPU, v1) | GPU wavefront path tracer: compute shader per-pixel independent paths (Möller–Trumbore brute force atas triangle soup storage, NEE matahari + shadow rays, cosine diffuse bounces + Russian roulette, emissive, langit gradien), akumulasi SPP antar-dispatch dengan seed deterministik, convert pass Reinhard; API `RigRenderer::render_wavefront_rgba` + `WavefrontTriangle::from_positions`. Terverifikasi render: dinding emissive merah + bayangan kartu occluder di lantai + deterministik per-seed. v1 terbatas: difus saja (tanpa glossy/transmission/volume), brute force tanpa BVH, tonemap Reinhard (bukan AgX) | push ini |

| K-REN22 (view layers, sebagian) | `ViewLayerSpec` (holdout/indirect-only/use-for-rendering/samples_override/material_override) + `UnifiedScene.view_layers/active_view_layer` dengan validasi `[CHECK]`; `evaluate_at` mengecualikan entitas holdout/indirect-only dari parts layer aktif (semantik v1: kontribusi indirect belum dibedakan di jalur GPU) dan layer non-render menghasilkan frame kosong; samples override menang atas backend spp di cabang JolteonCpu. Belum: override material/world per-layer yang diterapkan, koleksi holdout, format DPX/WebP/AVIF & codec EXR | push ini |

## Pembaruan & verifikasi akhir (`534cb7f9`, `cb908104`, `b5b6527b`, `ccc673f4`, `dc3ff858`)

- **Color management & Emissive NEE+MIS (`534cb7f9`, `REN-03`):** IEC 61966-2-1 exact sRGB di shader GPU + Blender AgX di wavefront; sampling segitiga emissive NEE + MIS di `path_cycles`.
- **Render passes 24-ch OpenEXR & AOV DAG (`cb908104`, `K-REN9`):** `encode_openexr` kini menulis 24 kanal ASCII-sorted incl. `MaterialID`, `Roughness`, `Variance`, `normal.X/Y`, dan `export.rs`/`video_export.rs` mengisi `Depth`/`Normal`/`ObjectMask`/`Albedo`/`Specular`/`GreasePencil` ke `CompositorDag`.
- **Path Guiding & Fast-GI AO (`ccc673f4`, `K-REN3`/`K-REN4`):** `GuidingField` dilatih pre-pass saat `guiding_enabled && spp >= 4` dan di-mixture-sample pada bounce difus di `path_cycles` tanpa bias; `CyclesSampling::ao_bounces > 0` mengevaluasi Fast-GI AO probe deterministik tanpa menggeser stream ZSobol utama.
- **ViewLayer material override & VolumeGrid3D (`b5b6527b`, `dc3ff858`):** `ViewLayerSpec.material_override` diterapkan di `JolteonCpu` dan `AetheriaWgpu`; `frame.volume_grids` diteruskan ke `JolteonCpu` (`K-SIM21`).
- **Gate verifikasi pasca-Batch C:** `cargo check --workspace --tests` **exit 0**; `render-cpu --lib` **46 passed**; `render-gpu --lib` **64 passed**; `scene-core --lib` **220 passed**; `jolteon_bridge` **2 passed**.
- **Sisa terjadwal (non-blokir):** MNEE manifold caustics, binary ML OIDN eksternal, GPU BVH wavefront penuh & VSM/OIT realtime.

## Belum dikerjakan (antrean sesuai §9 dokumen)

1. **Fase A sisa:** kabelkan modul terputus `render-gpu` (`SsgiSsrSettings`,
   `GpuVolumeSettings`, `IrradianceProbeSh`, `PlanarReflectionDesc`) ke
   `UnifiedScene`/studio-host/UI (K-REN10 sebagian).
2. **Fase B (K-REN10–K-REN20):** Reverse-Z, Occupancy OIT, VSM, Clustered LTC,
   Hi-Z raytrace + denoiser + Fast GI, Surfel/Sphere probes, Froxel, SS-SSS,
   TAA + velocity motion blur, bokeh DoF + overscan, multi-geometry GPU,
   EEVEE passes/Cryptomatte.
3. **Fase C (K-REN2–K-REN9, K-REN21–22):** GPU wavefront path tracer, OpenPGL
   path guiding, MNEE, neural OIDN hooks, VolumeStack + 4 phase functions,
   ray visibility/linking/lightgroups, kamera panoramik 7 + stereo + rolling
   shutter, 66 passes + multi-layer EXR, view layers, OCIO GPU↔CPU parity.
4. **Fase D (K-REN23–24):** kontrak LLM render headless penuh + Studio viewport
   shading switcher/slots/AOV viewer.
5. **Gate akhir dokumen (sebagian lulus):** `cargo check --workspace --tests` lulus;
   `cargo test -p render-cpu` (38+14+7+2), `cargo test -p render-gpu --lib` (29),
   `cargo test -p motion --lib` (69), `cargo test -p scene-core --lib` (35),
   `motion_anim_parity` e2e, vitest timeline/viewport terpilih — semua hijau pada
   commit-commit di atas. Belum: white-furnace/Cornell numerik GPU-vs-CPU <1%,
   MNEE interior kaca, benchmark 60 FPS terukur, EXR 66-pass penuh, Playwright
   Studio E2E (K-REN24) — butuh sesi verifikasi GPU khusus lanjutan.
