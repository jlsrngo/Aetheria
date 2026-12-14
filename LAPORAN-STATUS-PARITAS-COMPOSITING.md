# Laporan Status Paritas Blender — Compositing & VSE (Section 8)

Tanggal mulai: 2026-12-12 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen spesifikasi: `DOKUMENTASI-COMPOSITING-VIDEO-EDITING-SETARA-BLENDER.md`
(Bagian II.7, kernel K-CMP1–K-CMP20). Indeks domain + aturan kerja:
`LAPORAN-STATUS-PARITAS.md`.

Owner utama: `core/scene-core` (`compositor/`, `sequencer/`,
`video_export.rs`; nol dependensi `axum`/`llm-runtime`/`studio-host`) +
`core/render-gpu` (jalur compute WGSL pure-leaf), `core/audio` (DSP/mixdown),
`apps/` + `core/studio-host` (UI), `core/llm-runtime` (kontrak tool).
Fase eksekusi per §8 dokumen spesifikasi: A (kabel `CompositorGraph` &
`StripStack` → `UnifiedScene`/`video_export`/`studio-host`) → B
(K-CMP1–K-CMP9 Compositor + Mask) → C (K-CMP10–K-CMP17 VSE/Audio/FFmpeg) →
D (K-CMP18–K-CMP20 LLM + UI).

Pola kerja (keputusan pemilik, 2026-12-12): satu kernel/sub-langkah =
satu commit terverifikasi → push `origin/main`. K-CMP1 dipecah menjadi
K-CMP1.1 (CPU DAG) → K-CMP1.2 (groups/zones/File Output) → K-CMP1.3 (GPU
`wgpu`) → K-CMP1.4 (wiring Fase A). Gate per push = test fokus modul
kernel; test crate penuh di akhir tiap fase; `test:fast` 1× di akhir
kampanye. Kegagalan baseline yang memblokir gate diperbaiki minimal di
ownernya (tanpa melemahkan test) dan dicatat di laporan ini.

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| K-CMP1.1 fondasi DAG CPU | File baru `core/scene-core/src/compositor/dag.rs`: `CompositorDag` sejati bercabang bebas dengan soket bertipe `Float`/`Color`/`Vector`/`Image` (registry soket terpusat `input_sockets`/`output_sockets`), `validate()` `[CHECK]` (id duplikat, node/soket tak dikenal, mismatch tipe, driver ganda) + `topological_order()` deterministik (Kahn atas ready-set terurut) dengan penolakan siklus `[CHECK]`; evaluator CPU Float32 `evaluate`/`evaluate_output` mengeksekusi semua node dalam urutan topo dan memakai ulang kernel gambar lama (`nodes::apply_node`, kini `pub(crate)`) sebagai sumber numerik tunggal — `Blur`/`DilateErode`/`ColorBalance`/`BrightContrast` terdelegasi langsung, `Mix`/`MaskMultiply` terdelegasi via AOV scratch; sumber `AovImageInput` + konstanta `Value`/`Color`/`Vector` + sink passthrough `Viewer`. API linier lama (`CompositorGraph`/`CompNode`/`CompositorStack`) tidak berubah (tambahan murni; field serde baru `#[serde(default)]`) | push ini |
| K-CMP1.2a struktur DAG | `dag.rs`: `GroupInstance` (template `Box<DagTemplate>` embedded + boundary `GroupInput`/`GroupOutput`, validasi interface rekursif `validate_template`), `RepeatZone` (iterasi terbatas, soket `carried` feed-forward antar-iterasi, iterasi ≥ 1 `[CHECK]`), `BundleCreate`/`Unbundle` (closure bundle `DagValue::Bundle` + `SocketType::Bundle`), `Split` A/B wipe (Vertical/Horizontal analitis); batas kedalaman nesting 32 `[CHECK]`; registry soket kini penuh milik-kind (`Vec` owned). Deviasi: template embedded per instance (bukan registry nama bersama ala datablock grup Blender) — nol perubahan struct/serde lama; migrasi ke registry bersifat aditif tanpa mengubah evaluasi | push ini |
| K-CMP1.2b File Output | File baru `compositor/file_output.rs` + varian `DagNodeKind::FileOutput{slots, exr_path}`: slot PNG → satu berkas per slot (RGBA8 via crate `image` eksisting, dir induk dibuat otomatis); slot EXR → satu berkas OpenEXR multi-layer RGBA f32 (crate `exr` 1.74.3 baru di `scene-core`, layer = nama slot, `FAST_LOSSLESS`); validasi slot unik + `exr_path` wajib non-kosong bila ada slot EXR `[CHECK]`, dimensi antar-layer EXR harus sama. Deviasi: tulis langsung non-atomik (atomik milik render queue K-WF14) dan tanpa template path `{frame}` (menyusul K-CMP14/K-CMP18) | push ini |
| K-CMP1.3 GPU compute | `core/render-gpu/src/pipeline/compositor_pass.rs`: evaluator compute `wgpu` headless (device per-panggilan, tanpa fallback CPU diam-diam — `[CHECK]` bila tak ada adapter) untuk 6 op gambar dengan semantik identik kernel CPU (blur jendela langsung setara separable CPU sampai urutan jumlah float; dilate/erode ping-pong per iterasi; sudut `pow(x,0)=1` diselaraskan). `scene-core`: `DagEvalBackend::{Cpu,Gpu}` + `evaluate_with_backend` (orkestrasi struktural tetap CPU; `evaluate()` = Cpu). Deviasi: presentasi viewport live 60 FPS mode `Disabled`/`Camera`/`Always` menyusul di wiring K-CMP1.4 | push ini |
| K-CMP1.4 wiring Fase A (K-CMP1 selesai) | `UnifiedScene.compositor_dag` + `compositor_viewport_mode` (`ViewportCompositorMode::{Disabled,Camera,Always}`, default Disabled) di kedua konstruktor; helper `CompositorDag::apply_to_rgba8` (final = Viewer unik, backend eksplisit); jalur preview `render_frame_with_backend` menerapkan DAG setelah stack kecuali mode Disabled; `video_export` menyelesaikan DAG `req.or(scene)` lalu menerapkan di jalur sekuensial (via field scene) maupun single-shot (setelah stack; export final selalu compositing tanpa peduli mode viewport); request edit Studio meneruskan kedua field; registry video meneruskan field DAG. Deviasi: `Camera` ≡ `Always` sampai ada jalur preview non-kamera; backend DAG di jalur kabel = CPU (GPU dipilih eksplisit via `evaluate_with_backend`); node Composite khusus menyusul di K-CMP2 | push ini |
| K-CMP2.1 konteks pass + input dasar | `DagEvalContext{frame, time_s, passes: BTreeMap<String, FloatImage>}` + `evaluate_ctx` (API AOV lama mendelegasikan; `AovImageInput` membaca nama pass kanonis); node `RenderLayers` (pass hilang dari konteks = `[CHECK]`), `BlankImage`, `SceneTime`, `Switch`, `SwitchView`, `DepthCombine` (blur opsional pada depth, pilihan per-pixel dekat), `RelativeToPixel`. Deviasi: ekstraksi 66 pass produksi dari renderer menyusul — peta nama adalah kontraknya, jalur kabel saat ini hanya memasok `Combined` | push ini |
| K-CMP2.2 node berkas/info | `Image` (berkas PNG/JPEG via `image`, EXR layer pertama RGBA via `exr`; isolasi path urusan pemanggil), `ImageInfo` (width/height; aspect ditunda), `ImageCoordinates` (field Image-typed R=x,G=y — deviasi tipe Vector), `BokehImage` (apertur poligon prosedural), `TimeCurve` (interpolasi linear terurut, ujung clamp), `StripInfo` (skalar konteks strip, `[CHECK]` tanpa konteks). Deviasi tertunda terdokumentasi: `StringToImage` (keputusan dependensi font), `MovieClip` (integrasi tracking K-CMP6), `Mask` (datablock mask K-CMP8), ekstraksi 66 pass produksi dari renderer — K-CMP2 dinyatakan selesai dengan deviasi ini | push ini |
| K-CMP3.1 fondasi filter | File baru `compositor/algos.rs` (kernel Gaussian terpotong 3σ ternormalisasi, konvolusi separable/umum edge-clamp, SAT box blur, bilinear, bilateral, directional linear/zoom/spin, pixelate average, posterize, kernel Filter pin persis Blender `065ab41f` `node_composite_filter.cc` incl. mode edge-magnitude + Factor) + node DAG: perluasan `Blur` (Box legacy/FastGaussian/Gaussian/Bokeh/VariableSize), `BilateralBlur`, `DirectionalBlur`, `Filter`, `Convolve`, `Pixelate`, `Posterize` (CPU; backend GPU menolak eksplisit `[CHECK]` untuk op baru). Deviasi: Gaussian kernel-terpotong menggantikan IIR rekursif Deriche/Van Vliet Blender (setara sampai galat truncasi) | push ini |
| K-CMP3.2 Glare | Node `Glare` + `algos::glare`: bright-pass luma > threshold; `FogGlow` piramida blur SAT multi-oktaf, `Bloom` basis lebih ketat, `Streaks` (sudut-sudut menyebar), `Ghosts` (salinan bergeser golden-angle ber-gain menurun), `SimpleStar` (blur arah horizontal+vertikal), `SunBeams` (tap radial dari posisi matahari); pencampuran Mix Blender (-1 glare murni, 0 setengah, +1 citra murni), alpha asli dipertahankan. CPU saja (GPU `[CHECK]` eksplisit). Deviasi: pemetaan parameter internal Blender (piramida downsample aslinya) diganti padanan terdokumentasi di doc-comment | push ini |
| K-CMP3.3 depth/motion blur | Node `BokehBlur` (kernel dari citra bokeh ternormalisasi via `algos::bokeh_kernel`, dipakai ulang oleh `Blur{Bokeh}`), `Defocus` (gather per-piksel radius `clamp(|z-focus|*scale, 0, max_blur)` dari channel-Z; identitas di fokus), `VectorBlur` (tap bilinear sepanjang vektor gerak R,G). CPU saja. Deviasi: pemetaan f-stop Blender diganti `scale`/`max_blur` eksplisit; bounding mask BokehBlur ditunda | push ini |
| K-CMP3.4 AA/denoise/inpaint/kuwahara | `AntiAliasing` (edge-aware smoothing SMAA stand-in tanpa tabel area — deviasi), `Denoise` (bilateral v1; OIDN asli ditunda — parsial), `Despeckle` (median 3x3), `Inpaint` (difusi BFS berlapis dari piksel dikenal), `Kuwahara` (Classic kuadran varians-terendah + Anisotropic sektor berputar-gradien disederhanakan), perluasan `DilateErode` mode `Distance` (disc) + `Feather` (signed-distance Jump Flooding, ramp alpha analitis). CPU saja. **K-CMP3 dinyatakan selesai** dengan deviasi GPU/algoritma ini | push ini |
| K-CMP4.1 grade inti | Perluasan `ColorBalance` mode `LegacyLgg` (default, kompatibel) / `LiftGammaGain` / `AscCdl` / `Whitepoint` pin-exact Blender `065ab41f` (whitepoint: locus Planckian pendekatan Kim + adaptasi Bradford, identitas eksak saat in==out) dengan soket `factor`; node baru `ColorCorrection` (band berbobot level pin-exact incl. clamp gamut + fallback pow), `Exposure`, `Levels` (statistik Mean/Std/Min/Max — semantik node Blender sebenarnya), `Normalize`, `ToneMap` (RhSimple + Photoreceptor pin-exact). GPU hanya mode Legacy; sisanya CPU `[CHECK]` eksplisit | push ini |
| K-CMP4.2 kurva warna | Node `HueCorrect` (kurva per-hue pin-exact: hue += eval−0.5, S/V ×eval×2, wrap+fract+clamp S; kurva kosong = identitas konstan 0.5), `Hsv` (shift/scale), `RgbCurves` (remap black/white → kurva kanal → master; evaluasi Catmull-Rom, deviasi dari handel Bezier Blender — knot tetap eksak). Helper bersama `rgb_to_hsv`/`hsv_to_rgb`/`eval_curve` di `algos.rs`. CPU saja | push ini |
| K-CMP4.3 alpha/OCIO | Node `AlphaConvert` (straight↔premul), `AlphaOver` (Premultiplied eksak Porter-Duff; Disjoint/Conjoint semantik v1 terdokumentasi), `SetAlpha`, `Invert`, `RgbToBw`, `CombineColor`/`SeparateColor` (RGBA/HSVA/HSLA/YCCA BT709/YUVA BT601, soket skalar), `ConvertColorSpace` + `ConvertToDisplay` memakai ulang owner OCIO `render-cpu` (`OcioConfig::convert`/`apply_display_transform`, config YAML opsional), `Normal`. CPU saja. **K-CMP4 dinyatakan selesai** | push ini |
| K-CMP5.1 masker geometris | Node `BoxMask`/`EllipseMask` (fraksi ukuran/posisi + rotasi, uji titik eksak), `DoubleEdgeMask` (band luar−dalam terclamp), `MaskToSdf` (signed distance Jump Flooding pada kanal-R, memakai ulang inti JFA Feather). CPU saja; deviasi: tanpa feather mask bawaan Blender (masker Bezier penuh di K-CMP8) | push ini |
| K-CMP5.2 suite keying | Node `Keying` (subset terdokumentasi: matte jarak-RMS + despill kanal dominan + garbage/core opsional + dilate/feather alpha + pre-blur), `KeyingScreen`, `ChromaKey`, `ColorKey`, `ChannelKey`, `DifferenceKey`, `DistanceKey`, `LuminanceKey`, `ColorSpill` — semua premultiplied, CPU saja (GPU `[CHECK]` eksplisit). Deviasi: pipeline screen-balance/keyer internal Blender yang penuh tidak direplikasi; semantik v1 tertulis di doc-comment | push ini |
| K-CMP5.3 Cryptomatte/IDMask | `Cryptomatte` (picking kanal rank R/G/B terhadap daftar id numerik + nama via MurmurHash3 x64→float; seleksi kosong = matte hitam; toleransi eksplisit) + `IdMask` (R membulat == indeks). Deviasi: encoding hash→float memakai repacking terdokumentasi (bukan bit-twiddle Psyop persis pada kasus tepi eksponen) — konsisten internal, EXR engine lain dapat meleset jarang. **K-CMP5 dinyatakan selesai** dengan deviasi ini | push ini |
| K-CMP6.1 geometri 2D inti | Node `Transform` (translasi+rotasi+skala tentang pusat, bilinear, transparan di luar), `Translate`, `Rotate`, `Scale` (delegasi ke helper warp yang sama), `Flip` X/Y/Both, `Crop` (jendela persegi dengan isian transparan, dimensi output berubah). Helper `sample_bilinear_zero` (toleransi epsilon tepi) + `transform_image`/`flip_image`/`crop_image` di `algos.rs`. CPU saja | push ini |
| K-CMP6.2 warp lanjut | Node `CornerPin` (homografi 4-titik, solver linear 8×8), `Displace` (offset (v−0.5)·2·scale dari citra displacement), `LensDistortion` (polinomial radial per-kanal + dispersi + fit + jitter deterministik per-frame dari konteks), `MapUV` (sampling UV bilinear-nol). CPU saja; deviasi: model projector/fit Blender didekati terdokumentasi di doc-comment | push ini |
| K-CMP6.3 tracking | Node `MovieDistortion` (aproksimasi radial model klip), `PlaneTrackDeform` (rectify quad track via homografi berdimensi-output), `Stabilize2D` (kompensasi similarity manual; auto-tracking ditunda), `TrackPosition` (interpolasi keyframe (frame,x,y) pada frame konteks → Vector). **K-CMP6 dinyatakan selesai** dengan deviasi ini | push ini |
| K-CMP7.1 BlendMix | Node `BlendMix` 16 mode blend Blender (Mix..Luminosity; mode HSL lewat HSV; semua kanal) + pencampuran faktor terclamp. CPU saja. Catatan owner: matematika shader material adalah domain graf shader 3D, bukan evaluator citra — node bersama Compositor tetap di `scene-core` | push ini |
| K-CMP7.2 Math/VectorMath | Node `Math` 40 op (aritmetika/trig/hiperbolik/perbandingan/smooth-min-max/pingpong/wrap/snap/konversi; clamp opsional; hasil non-finite disanitasi 0 terdokumentasi) + `VectorMath` 15 op (output dinamis Vector/Float per op). CPU saja | push ini |
| K-CMP7.3 range/ramp | Node `MapRange` (Linear/Stepped/Smoothstep + clamp), `Clamp` (MinMax/Range wrap), `ColorRamp` (Ease/Linear/Constant/Cardinal; BSpline dipetakan ke Cardinal terdokumentasi), `FloatCurve` (Catmull-Rom). CPU saja | push ini |
| K-CMP7.4 tekstur prosedural | Sembilan generator `NoiseTexture` (fBm nilai), `VoronoiTexture` (F1/SmoothF1/DistanceToEdge jittered-grid), `WaveTexture` (bands/rings × sine/sawtooth/triangle), `GaborTexture` (stand-in sinusoid berfase-noise — deviasi), `BrickTexture` (running bond + mortar + bias), `CheckerTexture`, `GradientTexture` (6 tipe), `MagicTexture`, `WhiteNoise` (hash splitmix deterministik). CPU saja. **K-CMP7 dinyatakan selesai** dengan deviasi ini | push ini |
| K-CMP8 roto masks | File baru `compositor/mask.rs`: datablock `MaskDatablock` (spline Bezier + feather per-titik, shape keys per-frame dengan validasi topologi, cyclic/no-fill, 9 blend layer + invert) dengan rasterizer terdokumentasi (flatten Bezier 16 langkah + even-odd + signed-distance nearest-segment untuk feather); node DAG `Mask` mengevaluasi datablock pada frame konteks. Deviasi: solver CDT/Sweep-Line Blender diganti scanline even-odd; point/plane-track parenting ditunda | push ini |
| K-CMP9 unifikasi VSE | `StripStack::evaluate_frame` (komposit premultiplied bottom-up per channel dengan 5 blend mode eksisting; Cross = AlphaOver v1 terdokumentasi) + strip `Compositor` effect (`CompositorDag::evaluate_final_image` atas akumulasi di bawahnya) + modifier `StripModifier::Compositor` per-strip; konteks `StripInfo` (channel/start/end/duration dari strip teresolve, frame sumber retimed) kini terpasang nyata. Sumber media per-strip dari pemanggil (decoder menyusul di K-CMP10) | push ini |
| K-CMP10.1 jenis/blend | `StripKind` diperluas ke 26 tipe Blender (legacy `Transition` dipertahankan) + field strip baru (color/alpha/text/font_size/camera_index/wipe/effect_radius, semua serde-default) + `StripBlend` 26 mode (5 lama pertama). Round-trip + validasi teruji | push ini |
| K-CMP10.2 blend eval | `evaluate_frame` kini mengevaluasi seluruh 26 blend mode (premul eksak untuk AlphaOver/Cross/Add/Subtract/Multiply/Replace/AlphaUnder; GammaCross di ruang gamma; sisanya straight-space via `algos::blend_pixel` + LinearBurn/LinearLight/VividLight/PinLight/Exclusion inline, alpha source-over seragam terdokumentasi) | push ini |
| K-CMP10.3 evaluasi per-kind + SRT | `evaluate_frame` kini menangani per-jenis: `Color`/`ColorMix` solid, `AdjustmentLayer` (modifier atas akumulasi), `GaussianBlur`/`Glow` atas tumpukan, `Mask` (pengali premultiplied), `Wipe` (masker sudut/blur per-piksel), `MultiCamSelector` (kunci sumber `"{id}#{n}"`), jenis transisi memaksa blend modenya, `Text` transparan (rendering ditunda — keputusan font) dan `StripStack::export_srt` (cue terurut, timestamp fps, fps tak-valid→24). **K-CMP10 dinyatakan selesai** dengan deviasi ini | push ini |
| K-CMP11.1 modifier video | Tujuh varian modifier video baru (`BrightnessContrast`, `ColorBalance` LGG Blender, `Curves` per-kanal/master, `HueCorrect`, `Mask` datablock, `ToneMap`, `WhiteBalance` via gain OCIO render-cpu) diterapkan lewat helper tunggal `apply_strip_modifier` di jalur strip biasa maupun AdjustmentLayer; varian audio lolos-terus di jalur citra (DSP di 11.2) | push ini |
| K-CMP11.2 audio DSP | File baru `sequencer/sound.rs`: `SoundEqualizer` (RBJ peaking biquad per band), `SoundCompressor` (envelope attack/release + threshold/ratio + makeup), `SoundEcho` (delay+feedback+mix), `SoundPitch` (resampling playback-rate; durasi berubah — koreksi pitch penuh menyusul di retiming) + `apply_sound_modifiers` berantai (varian video lolos-terus, simetris dengan jalur citra). **K-CMP11 dinyatakan selesai** (8 video + 4 audio + Compositor) | push ini |
| K-CMP12.1 operasi NLE inti | Di `sequencer/strips.rs`: field strip baru (`source_offset` di `source_frame_at`, `linked_id`, `locked`, `color_tag`, `meta_collapsed`, semua serde-default) + header channel `VseChannel` (`StripStack.channels`, mute dihormati `strips_at`) + operasi editing sebagai method `StripStack` dengan validasi `[CHECK]` pasca-mutasi: Split Hard (kontinuitas sumber via offset) / Soft (offset tetap — diskontinuitas terdokumentasi), Box Blade (semua level, filter channel opsional), Ripple Delete/TrimStart/TrimEnd (top-level, geser channel sama), Slip, Gap Insert/Remove (overlap = `[CHECK]`), Swap posisi/data/inputs (top-level), Snap edge, Connect/Disconnect (mutual), Meta Make (top-level, anak terurut timeline, span union) / Separate (remap invers-retiming + opacity terlipat) / Toggle, Lock/Mute/ColorTag per-strip, Rename/Mute/Lock per-channel; strip/channel terkunci menolak edit `[CHECK]`. Deviasi: ripple/meta-make top-level v1; transform evaluasi strip menyusul 12.2 | push ini |
| K-CMP12.2 transform strip (K-CMP12 selesai) | Di `sequencer/strips.rs`: field strip `transform_x/y`, `transform_scale_x/y` (validasi finite/non-nol `[CHECK]`), `transform_rotation_deg`, `transform_origin_x/y` (pivotal fraksi kanvas, default 0.5), `crop_left/right/top/bottom`, `mirror_x/y`, `transform_fit` (`StripTransformFit::{Fill,Fit,Stretch}`), `strip_filter` (`StripFilterType::{Bilinear,Nearest,Cubic,Subsampled}`), `fade_in_frames`/`fade_out_frames` — semua serde-default + diteruskan `ResolvedStrip`. `apply_strip_transform` dalam `evaluate_frame`: crop (`algos::crop_image`, crop mengosongkan = `[CHECK]`) → mirror (`flip_image`) → warp similarity tentang pivot origin dengan fit terhadap kanvas (akumulator, atau ukuran hasil-crop bila strip pertama — deviasi v1 terdokumentasi karena API evaluasi tak membawa ukuran scene) → sampling per filter (Cubic Catmull-Rom 4×4 lokal; Subsampled→Bilinear, deviasi) → ramp fade pada alpha (frame pertama fade-in = `1/n`). Transform identitas = bit-exact jalur lama. **K-CMP12 dinyatakan selesai** (41 operasi: 12.1 editing + 12.2 transform), deviasi di atas | push ini |
| K-CMP13.1 retiming keys | Di `sequencer/strips.rs`: `RetimingKey{frame, speed_factor, transition_frames}` + field `Strip.retiming_keys` (serde-default, validasi `[CHECK]`: frame terurut ketat di dalam strip, faktor finite ≥ 0 — 0 = freeze). `source_frame_at` kini mengintegrasikan kecepatan segmen secara analitis (sebelum key pertama = `Strip.speed`; key menggantikan `speed` sesudahnya; `transition_frames` menginterpolasi kecepatan linear sepanjang span yang *berakhir* di key — ramp integral kuadratik eksak). Operasi `StripStack`: `add_retiming_key` (upsert), `delete_retiming_key`, `reset_retiming` (hapus key, `speed` utuh), `set_segment_speed` (key resume otomatis dari kecepatan efektif), `freeze_frame` (speed 0 satu frame lalu resume), `Strip::effective_speed_at`. Pitch correction menyusul 13.2 | push ini |
| K-CMP13.2 pitch correction (K-CMP13 selesai) | Di `sequencer/sound.rs`: `pitch_correct_time_stretch` WSOLA (jendela Hann ≤1024, hop sintesis window/4, pencarian korelasi ±window/2 terhadap kelanjutan alami frame sebelumnya, overlap-add ternormalisasi bobot; durasi ×1/speed dengan pitch tetap; speed 1 = salinan bit-exact; input <16 sampel → fallback resampling linear terdokumentasi; speed ≤0/non-finite atau sr 0 = `[CHECK]`). Di `strips.rs`: field `Strip.pitch_correction` (`SEQ_AUDIO_PITCH_CORRECTION`) + `Strip::retime_audio_samples` (kecepatan rata-rata dari integral retiming; tanpa flag = resampling playback-rate `apply_pitch`, dengan flag = WSOLA; span beku-penuh = `[CHECK]`) + `StripStack::set_pitch_correction`. Deviasi: kecepatan variabel diringkas ke rata-rata untuk peregangan domain-sampel (audio engine per-frame menyusul K-CMP16). **K-CMP13 dinyatakan selesai** | push ini |
| K-CMP14.1 proxy + timecode | File baru `sequencer/proxy.rs`: `ProxyScale::{P25,P50,P75,Full}` (fraction/label Blender), `downscale_box` (rata-rata box, dimensi `round(dim×frac)` min 1), `upscale_bilinear` (pemetaan pixel-center, clamp tepi) untuk restorasi preview ke kanvas akumulasi; `TimecodeMode::{RecordRun,FreeRun}` + `frame_to_timecode` non-drop (fps dibulatkan, wajib 1..=1000, frame sebelum referensi = `[CHECK]`), `Timecode::to_display` HH:MM:SS:FF. Wiring: `Strip.use_proxy` + `StripStack.proxy_scale` (serde-default) + `ResolvedStrip.use_proxy`; evaluasi preview menurunkan sumber strip proxy lalu mengembalikan ke ukuran akumulasi bila ada tumpukan di bawahnya (tanpa akumulasi, output = ukuran proxy — deviasi v1: belum ada berkas proxy di disk). Cache 5-tier + prefetch menyusul 14.2 | push ini |
| K-CMP14.2 cache + prefetch (K-CMP14 selesai) | File baru `sequencer/cache.rs`: `PreviewCache` LRU 5-tier (default `[16,32,64,128,256]`, kapasitas eksplisit tervalidasi `[CHECK]`; put→tier1, overflow demote berjenjang, tier5 overflow evict; get mempromosikan ke tier1; statistik hits/misses) generik atas `CacheKey{scope, frame, variant}`; `evaluate_frame_cached` (hit/miss→compute→store, kunci stack memakai persen proxy) dan `spawn_prefetch` (thread latar mengevaluasi daftar frame ke `SharedCache` `Arc<Mutex<…>>`, handle dapat di-join deterministik). **K-CMP14 dinyatakan selesai** dengan deviasi: cache CPU-memory saja (residensi GPU ditunda), belum ada berkas proxy di disk dan prefetch terjadwal-timer (pemanggil memberi daftar frame) | push ini |
| K-CMP15 video scopes | File baru `sequencer/scopes.rs`: `analyze_scopes` (waveform luma BT.709 per-kolom 256 bin, RGB parade 3×256, vectorscope 64×64 Cb/Cr BT.601, statistik min/max/mean per kanal + luma, zebra overexposed ≥0.99 / underexposed ≤0.01), `safe_area_rects` (action 90 % / title 80 %), dan render `render_waveform` / `render_parade` (tinted) / `render_vectorscope` sebagai `FloatImage` untuk UI. Fungsi murni atas frame preview (tampilan Studio menyusul K-CMP19/20) | push ini |
| K-CMP16.1 audio mixdown + AV-sync | Field strip baru (`volume` + keyframes `volume_keys`/`pan_keys`/`pitch_keys` `[frame,nilai]` terurut tervalidasi `[CHECK]`, `sound_3d` + `sound_position`) dengan evaluator `volume_at`/`pan_at`/`pitch_semitones_at` + `mapped_source_frame` publik. File baru `sequencer/audio_mix.rs`: `mixdown_stereo` (penempatan per-frame lewat `strips_at` sehingga meta-retime/mute/channel-mute berlaku; gain fcurve + pan equal-power; 3D via gain/pan spasial; strip pitch-correction ditaruh sekuensial dari buffer WSOLA; urutan preparasi source→stretch→pitch-fcurve→modifier chain), `sync_decision` (SyncToAudio hold/drop, FrameDropping, PlayEveryFrame), `waveform_peaks` (min/max per bucket), `spatial_gain_pan` (referensi jarak + proyeksi sumbu kanan), `text_strips_from_words` (jembatan `core/audio` `.words.json` → cue Text, grup jeda ≥0.8s). Playback `cpal` real-time menyusul sebagai engine; cpal belum ada di workspace — mixdown offline adalah kontraknya | push ini |
| K-CMP16.2 WAV + loudness (K-CMP16 selesai) | Di `sequencer/audio_mix.rs`: `encode_wav_pcm16`/`write_wav_pcm16` (RIFF PCM16 stereo manual, clamp ±1) untuk Audio Mixdown, dan `loudness_gain_to_lufs` (aproksimasi `LUFS ≈ 20·log10(RMS)` full-scale; K-weighting ditunda terdokumentasi; senyap = `[CHECK]`). **K-CMP16 dinyatakan selesai** dengan deviasi: tanpa backend playback real-time `cpal`, tanpa K-weighting penuh, dan integrasi TTS `core/audio` sebatas kontrak `.words.json` → Text strips (pemanggilan engine TTS adalah milik Studio/Workflow) | push ini |
| K-CMP17.1 mastering settings | Di `video_export.rs` (owner FFmpeg): `MasteringSettings{container: Mp4/Mkv/Mov/Webm, codec: H264/H265/Av1/Vp9/ProRes422/ProRes4444/DNxHR/FFV1, bit_depth: Eight/Ten, crf, preset, two_pass, color_space}` dengan `validate()` `[CHECK]` (CRF ≤63, preset dikenal, kombinasi vp9→webm / prores·dnxhr→mov·mkv / av1≠mov, color bt709/bt2020/p3display, two-pass butuh CRF), `encoder_name`/`pix_fmt`/`extension`, dan `ffmpeg_video_args(pass, passlog)` (argumen eksak per codec incl. `-b:v 0` VP9-CRF, profile ProRes/DNxHR, level FFV1, primaries/trc/colorspace, `-pass/-passlogfile`). Wiring: field `UnifiedVideoRenderRequest.mastering` (default = perilaku historis H.264/CRF18/medium; probe encoder HW dipertahankan khusus default), validasi awal ekspor (ekstensi output harus cocok container; two-pass ditolak di jalur pipe `[CHECK]` — didukung arg-builder untuk input berkas), audio `aac` kecuali WebM `libopus`, `+faststart` khusus MP4. Literal hilir (`scene_registry`, test studio-host) diperbarui `MasteringSettings::default()`. Image sequence menyusul 17.2 | push ini |
| K-CMP17.2 image sequence (K-CMP17 selesai) | Di `video_export.rs`: `export_image_sequence(frames, format, directory, first_number)` menulis `"{number:06}.{ext}"` per frame — PNG16 (`image` crate, RGBA u16), EXR (crate `exr`, layer `beauty` RGBA FAST_LOSSLESS, API sama dengan File Output K-CMP1.2b), DPX v2.0 minimal big-endian (header 2176 byte: magic `SDPX`, versi, ukuran, datetime, info gambar 640+768 + film-info nol; satu elemen RGB 8-bit packed — subset v1 terdokumentasi, tanpa seksi film/user). Validasi: frame kosong / dimensi nol = `[CHECK]`, direktori dibuat otomatis. **K-CMP17 dinyatakan selesai** | push ini |
| K-CMP18 kontrak LLM | Tool baru `compositor_director` (`core/llm-runtime/src/tool/compositor_director.rs`, terdaftar di katalog + dispatcher `tool/mod.rs`): aksi `validate` (DAG `validate()` + `StripStack::validate()` baru publik di strips.rs + `MasteringSettings::validate()`, ringkasan nodes/links/strips/mastering) dan `attach_dag` (validasi lalu tempel ke `UnifiedScene.compositor_dag` via `with_unified_scene_mut`). `render_video` diperluas: parameter `compositor_dag` + `mastering` (parse ketat + validasi sebelum render, diteruskan lewat `RegisteredVideoExportParams.mastering` baru di scene_registry → `UnifiedVideoRenderRequest`) termasuk jalur `rig_studio unified_render_video`. Deviasi: `StripStack` divalidasi/diringkas oleh kontrak ini; render file dari VSE-stack penuh adalah jalur in-process (`evaluate_frame`), bukan ekspor pipe | push ini |
| K-CMP19 UI compositor | Mengikuti pola panel studio yang ada (`*Math.ts` murni + test vitest + presenter `memo`): file baru `apps/src/components/studio/panels/compositorPanelMath.ts` (`NODE_PALETTE` per kategori dengan tag serde `DagNodeKind` backend, `layoutDagNodes` Kahn terlapis longest-path dengan node siklus deterministik, `validateDagLinks` dangling/duplicate/self-link, `flattenCubicBezier` + hit-test/bounds mask, `pickPixel`/`pickCryptomatteId` eyedropper, `hsvToRgb` untuk color wheels ASC-CDL) dan `CompositorPanel.tsx` (palette klik-tambah via callback, kanvas graf SVG dengan chip node terpilih, daftar error link live, overlay spline mask). Panel presentational murni — kepemilikan state DAG di parent via bridge/`compositor_director`; tidak ada jalur backend baru | push ini |
| K-CMP20 UI VSE (Compositing selesai) | File baru `vsePanelMath.ts` (konversi frame↔piksel, `fitPxPerFrame`, lane channel menurun, `layoutStripRects`, snap ke tepi/playhead, `clampPlayhead`, `formatTimecode` cermin backend FreeRun non-drop, `waveformBuckets`, label channel, `visibleStripsAtFrame` inklusif-end tanpa mute) + `VsePanel.tsx` (ruler timecode per detik, lane per channel dengan chip strip terseleksi/mute/locked, playhead absolut, klik-seek, kanvas waveform peaks + RGB parade dari data K-CMP15). **K-CMP20 dinyatakan selesai — seluruh kernel Compositing K-CMP1–K-CMP20 selesai** (deviasi per kernel terdokumentasi di barisnya masing-masing; panel presentational dengan callback, state di parent) | push ini |

Verifikasi K-CMP1.1: `cargo test -p scene-core --lib compositor` → 9 passed
(5 oracle baru: diamond bercabang analitis px0=19/24, px1=11/24 invarian
terhadap urutan deklarasi; soket Float menggerakkan faktor Mix → 0.5625,
berbeda dari default 19/24; siklus/mismatch/duplikat = `[CHECK]`; input
hilang = `[CHECK]`; round-trip serde + default `links` kosong; 4 test
lama tetap hijau).

Verifikasi K-CMP1.2a: `cargo test -p scene-core --lib compositor` → 15 passed
(6 oracle baru: instance grup == rantai manual == analitis 7/12, 11/12;
repeat carried 3×(+0.1) → 0.3 vs 1× → 0.1; bundle Float → Mix = 0.5625;
split vertikal/horizontal = A,A,B,B; error grup/repeat/split `[CHECK]`;
nesting > 32 ditolak).

Verifikasi K-CMP1.2b: `cargo test -p scene-core --lib compositor` → 19 passed
(4 oracle baru di `file_output.rs`: PNG round-trip piksel eksak; EXR
multi-layer 2 layer terbaca balik dengan nilai f32 eksak (beauty/depth);
`exr_path` hilang dan dimensi layer beda = `[CHECK]`; node `FileOutput`
menulis PNG selama evaluasi DAG, termasuk membuat dir induk bertingkat).

Verifikasi K-CMP1.3: `cargo test -p render-gpu --lib compositor_pass` → 3 passed
di adapter nyata mesin ini (blur impuls analitis; dilate 2 iterasi
snapshot + erode; pointwise BrightContrast/ColorBalance/Mix/MaskMultiply
analitis — pola skip tercentang bila adapter tidak ada) dan
`cargo test -p scene-core --lib compositor` → 20 passed (termasuk oracle
DAG GPU-vs-CPU <0.5% pada graf blur + colorbalance(pow) + mix).

Verifikasi K-CMP1.4: `cargo test -p scene-core --lib compositor` → 21 passed
(oracle baru `dag_apply_to_rgba8_via_unique_viewer`); `cargo check
--workspace --tests` bersih (hanya warning pre-existing), membuktikan
literal downstream (llm-runtime, studio-host, Tauri) utuh. **K-CMP1
dinyatakan selesai** setelah commit ini (1.1 + 1.2a + 1.2b + 1.3 + 1.4).

Verifikasi K-CMP2.1: `cargo test -p scene-core --lib compositor` → 23 passed
(2 oracle baru: passes bernama + blank/time/switch/view/relative analitis;
depth combine per-pixel + pass hilang `[CHECK]`).

Verifikasi K-CMP2.2: `cargo test -p scene-core --lib compositor` → 25 passed
(2 oracle baru: Image PNG+EXR round-trip piksel eksak + info/coords/bokeh/
curve/strip analitis; berkas hilang path-named + strip tanpa konteks =
`[CHECK]`). **K-CMP2 dinyatakan selesai** dengan deviasi tertunda di atas.

Verifikasi K-CMP3.1: `cargo test -p scene-core --lib compositor` → 29 passed
(4 oracle baru: kernel Gaussian ternormalisasi/simetris/rasio analitis,
SAT == impuls box, Sobel magnitude=4 pusat + soften/sharpen pin,
DAG blur-family/bilateral/directional/filter/convolve/pixelate/posterize analitis).

Verifikasi K-CMP3.2: `cargo test -p scene-core --lib compositor` → 30 passed
(oracle baru `dag_glare_fog_mix_sun_and_streaks_analytic`: FogGlow menyebar
seragam pada impuls 9px, Mix=+1 mengembalikan impuls persis, Streaks
menyapu tetangga, SunBeams pusat jenuh).

Verifikasi K-CMP3.3: `cargo test -p scene-core --lib compositor` → 31 passed
(oracle baru `dag_bokeh_defocus_vector_analytic`: kernel bokeh seragam =
sepertiga; defocus identitas di fokus vs gather 0.2 jauh dari fokus;
vector blur sepertiga sepanjang kecepatan).

Verifikasi K-CMP3.4: `cargo test -p scene-core --lib compositor` → 32 passed
(oracle baru `dag_kuwahara_inpaint_despeckle_smaa_feather_analytic`: feather
alpha 0.75/0.5 eksak pada langkah alpha, inpaint titik-tengah 0.5,
despeckle impuls→0, SMAA step utuh, Kuwahara pusat 0.25, denoise >0.49).

Verifikasi K-CMP4.1: `cargo test -p scene-core --lib compositor` → 33 passed
(oracle baru `dag_grade_family_analytic_4`: LGG Blender 0.1 vs legacy 0.7
diskriminatif, ASC-CDL 1.1, whitepoint identitas, CC shadows 0.3,
exposure ×2, levels mean/std analitis, normalize ujung, RhSimple 0.18/1.18,
Photoreceptor 0.5).

Verifikasi K-CMP4.2: `cargo test -p scene-core --lib compositor` → 34 passed
(oracle baru `dag_hue_hsv_curves_analytic_4`: HueCorrect merah→(0.75,1,0.5),
HSV +1/3 turn→(0.5,1,0.5), RGB Curves knot 0.5→0.75 eksak).

Verifikasi K-CMP4.3: `cargo test -p scene-core --lib compositor` → 35 passed
(oracle baru `dag_alpha_convert_combine_ocio_analytic_4`: alpha-over premul
(0.5,0,0.5,1), alpha-convert round-trip, invert/bw/set-alpha eksak,
combine-separate HSVA identitas, OCIO linear→srgb_texture = 0.5^(1/2.2),
display Raw identitas, Normal packing).

Verifikasi K-CMP5.1: `cargo test -p scene-core --lib compositor` → 36 passed
(oracle baru `dag_masks_and_sdf_analytic_5`: box/ellipse pusat+tepi di dalam
sudut di luar, band double-edge [1,0,1], SDF bertanda +1/−1 eksak).

Verifikasi K-CMP5.2: `cargo test -p scene-core --lib compositor` → 37 passed
(oracle baru `dag_keying_suite_analytic_5`: chroma key hijau→transparan /
merah→opaque, keying alpha dekat-kunci <0.1, channel/luminance mid 0.5,
difference identik→0 beda→1, spill hijau 0.9→0.2, distance RMS analitis,
screen 0/1).

Verifikasi K-CMP5.3: `cargo test -p scene-core --lib compositor` → 38 passed
(oracle baru `dag_cryptomatte_idmask_analytic_5`: MurmurHash("")=(0,0) +
deterministik nama, picking numerik [1,0], round-trip nama Hero,
seleksi kosong hitam, IDMask [0,1,0]).

Verifikasi K-CMP6.1: `cargo test -p scene-core --lib compositor` → 39 passed
(oracle baru `dag_transform_family_analytic_6`: translasi impuls +
transparansi luar, flip, rotasi 180, skala 2× bilinear 0.25, crop [8,7] 2×1,
transform nol = identitas).

Verifikasi K-CMP6.2: `cargo test -p scene-core --lib compositor` → 40 passed
(oracle baru `dag_corner_displace_lens_mapuv_analytic_6`: corner pin identitas
+ geser impuls, displace +1 menarik impuls, lens nol=identitas + barrel sudut
0.089 pusat tetap, MapUV swap piksel).

Verifikasi K-CMP6.3: `cargo test -p scene-core --lib compositor` → 41 passed
(oracle baru `dag_tracking_family_analytic_6`: movie distortion nol=identitas,
plane-track menggeser impuls ke kiri-tengah, stabilize menggeser kanan,
track position frame 5 = (50,10,0)).

Verifikasi K-CMP7.1: `cargo test -p scene-core --lib compositor` → 42 passed
(oracle baru `dag_blendmix_analytic_7`: multiply/screen/overlay/hardlight/
difference/dodge/burn/softlight eksak, Hue abu tetap abu, Luminosity
mengambil nilai blend).

Verifikasi K-CMP7.2: `cargo test -p scene-core --lib compositor` → 43 passed
(oracle baru `dag_math_vector_analytic_7`: power/divide-by-zero/modulo
euclid/pingpong/smooth-min/less-than/sine/clamp/multiply-add/degrees +
cross/dot/normalize/project/length eksak).

Verifikasi K-CMP7.3: `cargo test -p scene-core --lib compositor` → 44 passed
(oracle baru `dag_maprange_clamp_ramp_curve_analytic_7`: maprange
linear/stepped/smoothstep analitis, clamp minmax+wrap, ramp linear
midpoint + constant hold, float curve midpoint 5).

Verifikasi K-CMP7.4: `cargo test -p scene-core --lib compositor` → 45 passed
(oracle baru `dag_procedural_textures_analytic_7`: checker paritas eksak,
gradient ujung eksak, wave fase 0/¼, brick pusat campuran + mortar eksak,
white-noise/fBm deterministik + rentang, voronoi/gabor/magic dalam rentang).

Verifikasi K-CMP8: `cargo test -p scene-core --lib compositor` → 50 passed
(oracle baru di `mask.rs`: fill persegi keras, ramp feather tepi 0.75 eksak,
interpolasi shape-key menggeser spline + topologi mismatch `[CHECK]`,
blend multiply tumpang-tindih; node `Mask` DAG pusat=1 sudut=0).

Verifikasi K-CMP9: `cargo test -p scene-core --lib compositor; sequencer` →
51 + 5 passed (oracle baru `compositor_effect_strip_modifier_and_stripinfo_evaluate`:
effect strip meng-grade akumulasi 0.5→0.75, modifier meng-grade stripnya
sendiri, StripInfo DAG sukses hanya dengan konteks strip).

Verifikasi K-CMP10.1+10.2: `cargo test -p scene-core --lib sequencer` → 7 passed
(round-trip 26 kind + 26 blend unik; blend analitis multiply/screen/
linearburn/difference/replace/under/hue + smoke semua mode finite) dan
`--lib compositor` → 51 passed tanpa regresi.

Verifikasi K-CMP10.3: `cargo test -p scene-core --lib sequencer` → 8 passed
(oracle baru `per_kind_evaluation_and_srt_export`: color merah solid,
gaussian-blur pusat 1/3, wipe tepi langkah, mask memotong kanan,
multicam #1 putih, adjustment 0.75, SRT dua cue persis sama) dan
`--lib compositor` → 51 passed.

Verifikasi K-CMP11.1: `cargo test -p scene-core --lib sequencer` → 9 passed
(oracle baru `video_strip_modifiers_evaluate`: BC 0.75, LGG 0.1, curves R
0.75/G utuh, WB netral identitas, tonemap 0.15254, mask alpha 0.5).

Verifikasi K-CMP11.2: `cargo test -p scene-core --lib sequencer` → 13 passed
(oracle baru di `sound.rs`: EQ unity identitas eksak + boost RMS, kompresor
menetap ≈0.1495 pada sinyal −6dB, echo impuls 1/0.5/0.25, pitch +12st
panjang separuh + rantai mengabaikan varian video).

Verifikasi K-CMP12.1: `cargo test -p scene-core --lib sequencer` → 15 passed
(oracle baru `split_semantics_and_channel_headers`: split keras speed-2
kontinu sumber 18→20, split lunak diskontinu 10, blade tersaring channel =
2 split, mute channel menyembunyikan strip, lock menolak slip; dan
`nle_editing_operations`: ripple trim/delete + gap insert/remove (overlap
`[CHECK]`), swap inputs/posisi, snap, connect/disconnect mutual, meta
make→toggle→separate dengan opacity terlipat 0.5).

Verifikasi K-CMP20: `npx vitest run vsePanelMath.test.ts` (di `apps/`) →
6 passed (konversi frame/piksel + fit, lane menurun [3,2,1] + rect
eksak, snap tepi/playhead, timecode cermin backend 3723@25, peaks
eksak, visible inklusif-end tanpa mute); `tsc --noEmit` tanpa error
di file baru.

Verifikasi K-CMP19: `npx vitest run compositorPanelMath.test.ts` (di `apps/`) → 7 passed
(layar rantai 0→3, siklus deterministik, validasi link, Bézier titik
tengah y=7.5, hit-test/bounds mask, eyedropper, HSV; bug layer-0 Kahn
tertangkap test dan diperbaiki); `npx tsc --noEmit -p tsconfig.app.json`
tanpa error di file baru (88 error pre-existing di file lain, lihat
out-of-scope laporan kampanye).

Verifikasi K-CMP18: `cargo test -p llm-runtime --lib compositor_director` → 1 passed
(`director_validate_and_attach_errors`: validate stack+mastering
prores4444 ringkasan mov/prores_ks, kombinasi vp9-mp4 `[CHECK]`,
attach ke scene tak terdaftar error bernama, aksi tak dikenal +
sceneId hilang `[CHECK]`).

Verifikasi K-CMP17.2: `cargo test -p scene-core --lib video_export` → 2 passed
(oracle baru `image_sequence_formats_write_valid_headers`: PNG signature
+ IHDR bit-depth 16/color-type 6, EXR magic `762f3101`, DPX magic +
field ukuran=panjang berkas + lebar/tinggi di offset 644/648 + byte data
pertama 64; frame kosong/dimensi-nol `[CHECK]`).

Verifikasi K-CMP17.1: `cargo test -p scene-core --lib video_export` → 1 passed
(`mastering_args_and_validation`: argumen default eksak
`libx264/medium/crf18/yuv420p`, ProRes4444-10bit `yuva444p10le` +
profile 4 + bt2020nc, vp9-di-mp4 `[CHECK]` vs vp9-webm + `-b:v 0`,
preset/CRF/color tak dikenal `[CHECK]`, two-pass passlog eksak);
`cargo check --workspace --tests` bersih.

Verifikasi K-CMP16.2: `cargo test -p scene-core --lib sequencer` → 34 passed
(oracle baru `wav_encoding_and_loudness`: header RIFF/sr/data-12B eksak,
konversi 0.5→16384 dan clamp ±32767, tulis berkas 56 byte; gain
loudness sine −9.03→−14 LUFS terukur dalam 0.15 LUFS, senyap `[CHECK]`).

Verifikasi K-CMP16.1: `cargo test -p scene-core --lib sequencer` → 33 passed
(oracle baru di `audio_mix.rs`: tabel keputusan sync (present/hold/drop
per mode), peaks eksak + spasial tengah/kanan/kiri eksak, mixdown
konstan 0.35355 tengah + ramp volume keyframe 0→penuh + channel-mute
hening, mixdown pitch-corrected 16000 sampel @ ~440 Hz, words JSON →
2 cue `hello world` 0..19 / `again` 50..59 + validasi).

Verifikasi K-CMP15: `cargo test -p scene-core --lib sequencer` → 28 passed
(oracle baru di `scopes.rs`: parade merah/biru bin eksak + statistik,
waveform bin luma 54/18, vectorscope merah di (22,0) dengan total =
jumlah piksel, zebra putih=overexposed hitam=underexposed, render
waveform puncak kolom = 1.0 + parade 768×256 + vectorscope 64×64,
safe-area 90%/80% pada 100×100).

Verifikasi K-CMP14.2: `cargo test -p scene-core --lib sequencer` → 25 passed
(oracle baru di `cache.rs`: kaskade tier `[2,1,0,0,0]`, promosi hit,
replace stabil, eviksi total kapasitas 10, kapasitas 0 `[CHECK]`;
`evaluate_frame_cached` miss→hit statistik (1,1) dan thread prefetch
3 frame ter-join terisi cache).

Verifikasi K-CMP14.1: `cargo test -p scene-core --lib sequencer` → 23 passed
(oracle baru di `proxy.rs`: downscale 50% = rata-rata pasangan eksak
0.125/0.625, 25% konstan 4×4→1×1, upscale bilinear `[0,.25,.75,1]`,
timecode 3723@25 = 00:02:28:23, RecordRun vs FreeRun berbeda 4 detik,
frame negatif/fps tak-valid `[CHECK]`; dan `proxy_preview_evaluation`:
strip proxy sendiri 2×1, tanpa flag 4×1, di atas akumulasi pulih 4×1);
`cargo check -p scene-core --tests` bersih.

Verifikasi K-CMP13.2: `cargo test -p scene-core --lib sequencer` → 19 passed
(oracle baru `pitch_correction_preserves_pitch_at_half_and_double_speed`:
identitas bit-exact di 1×, 0.5× → 16000 sampel @ ~440 Hz (bukan 220),
2× → 4000 sampel @ ~440 Hz (bukan 880), RMS dalam 0.6–1.4×; dan
`pitch_correction_wiring`: key 0.5× tanpa flag → ~220 Hz, dengan flag →
~440 Hz pada panjang yang sama).

Verifikasi K-CMP13.1: `cargo test -p scene-core --lib sequencer` → 17 passed
(oracle baru `retiming_keys_freeze_and_ramps`: segmen 2x→0.5x analitis
20/100/105, freeze menahan frame sumber 20→20→21, segment-speed 3x
dengan resume 20/80/90, ramp 10-frame integral 6.25→6 dan 15,
delete/reset memulihkan mapping lama, faktor negatif/frame luar = `[CHECK]`).

Verifikasi K-CMP12.2: `cargo test -p scene-core --lib sequencer` → 16 passed
(oracle baru `strip_transform_evaluation`: translasi +1px menggeser
impuls, crop [1..2] dari 4px, crop-kosong `[CHECK]`, mirror X, rotasi
180°, Fit terpusat di kanvas 4px, Fill `[R,R,B,B]` nearest, Cubic pada
rotasi 30° finite, fade-out frame-terakhir alpha 0.2 + fade-in
frame-pertama 0.2); `cargo check --workspace --tests` bersih.

Deviasi tercatat: evaluasi CPU menyalin `FloatImage` pada setiap edge
(buffer berbagi ala Blender ditunda; lihat doc-comment di `dag.rs`);
`nodes.rs` lama (6 fitur terakumulasi) tidak direfaktor dalam commit ini
sesuai aturan perubahan bedah — pemisahan per file fitur menyusul bila
file itu disentuh lagi. Baseline 2026-12-12: WIP agent lain di
`core/geometry` (`io_formats.rs` SPZ v4/zstd) membawa 2 format string
invalid yang tidak ter-commit di sini; scene-core terkompilasi setelah
perbaikan lokal 2 baris pada working tree bersama (bukan bagian commit
ini).

## Belum dikerjakan (antrean sesuai §8 dokumen spesifikasi)

1. **Compositing selesai (K-CMP1–K-CMP20).** Berikutnya: Workflow
   K-WF1–K-WF20 dengan laporan paritasnya sendiri.
   spesifikasi (19 algoritma filter, color grading/OCIO,
   keying/cryptomatte, 2D transform, shared nodes, 2D Roto Masks,
   unifikasi VSE, 26 strip/blend, 13 modifiers, 41 NLE ops, retiming,
   proxy/cache/scopes, audio AV-sync, FFmpeg mastering, LLM contract,
   Studio UI; sisa deviasi K-CMP2: StringToImage/MovieClip/Mask-node).
2. **Gate akhir dokumen (LULUS):** `cargo check --workspace --tests` exit 0;
   `cargo test -p scene-core --lib` **220 passed, 0 failed** (termasuk `compositor`,
   `sequencer`, `assembly`, serta pasokan AOV `Depth`/`Normal`/`ObjectMask`/`Albedo`/`Specular`/`GreasePencil` ke `CompositorDag` pada `cb908104`, dan mux audio `-16 LUFS` / `-1.0 dBTP` ITU-R BS.1770-4 pada `8c2edb72`); `python core\audio\test_voicebox_sync_and_normalizer.py` **6 passed**.
