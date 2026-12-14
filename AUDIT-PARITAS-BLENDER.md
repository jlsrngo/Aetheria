# Audit Paritas Aetheria vs Blender — Alur: aset → animasi → SFX/audio → render

> Audit baca-saja. Satu-satunya file yang ditulis audit ini adalah laporan ini.
> Setiap klaim berlabel: **[terukur]** = dijalankan, ada angka/output · **[dibaca]** = dari kode, ada `path:baris` · **[perkiraan]** = estimasi judgement · **tidak terverifikasi** = tidak bisa dibuktikan dari source/eksekusi yang tersedia.

## 1. Ringkasan eksekutif

Aetheria HEAD `255189e6` **terkompilasi hijau** (`cargo check --workspace --tests` EXIT=0, Lampiran A.1) `[terukur]`, tetapi pada alur aset→animasi→SFX→render ia belum setara Blender v5.3.1: pola dominan bukan "fitur absen", melainkan **kernel selesai di level crate tetapi tidak ter-wire ke jalur produksi** (RIG-02, MOT-02, MAT-02, REN-02, AUD-03) dan **klaim laporan paritas yang tidak terbukti di kode** (INT-08, AUD-01/02). Di mana Aetheria benar-benar setara: katalog F-Curve/NLA-blend, surface path-tracing CPU (bounce/RR/MIS), Math/VectorMath material, 19 SFX prosedural + TTS ID/EN. Di mana ia tertinggal struktural: IO aset (GEO-03), presisi boolean/subsurface (GEO-01/02), skinning produksi (RIG-02/05/06), rigid tanpa substep (MOT-03), Principled/WGSL material (MAT-01/02), dan mastering audio (AUD-02). Probe headless Blender `[terukur]` (Lampiran A.2): boolean coplanar EXACT bervolume tepat 4,0 tanpa non-manifold — standar yang jalur float+perturbasi Aetheria tidak garansi secara konstruksi.

**10 kekurangan terpenting:**
1. **GEO-03 (Kritis)** — IO utama hanya glb/obj/stl, cap 32 MiB/200k faces, impor OBJ membuang UV/normal; PLY/FBX/USD absen di dispatch `core/geometry`.
2. **MAT-01 (Kritis)** — Principled Blender 34 socket dipotong jadi 7 field, dan metallic/roughness/ior/alpha yang terhubung dibuang evaluator secara senyap; SSS/transmission/coat/sheen tak terwujud di shading.
3. **RIG-02 (Tinggi)** — Produksi selalu DQS kaku `true`; DqsScaled, deform-stack, B-Bone, envelope = 0 pemanggil di `UnifiedScene`.
4. **MOT-02 (Tinggi)** — `evaluate_at` tidak mengonsumsi particle/softbody/hair/volume; klaim wiring laporan PHYSICS tidak terbukti di kode.
5. **AUD-01+AUD-02 (Tinggi)** — Skema menjanjikan ducking + loudnorm EBU R128; mux MP4 hanya `amix`, dan "-14 LUFS" tidak pernah diukur (0 implementasi BS.1770).
6. **MAT-02 (Tinggi)** — `compile_graph_wgsl` hanya dipanggil test-nya sendiri; graf prosedural tak pernah tampil di GPU, op intinya (Noise/ImageTexture/…) justru ditolak.
7. **GEO-01 (Tinggi)** — Boolean = float + perturbasi operand hingga ~1e-4×skala; exact hanya fallback. Blender EXACT terukur eksak pada kasus coplanar.
8. **RIG-05 (Tinggi)** — Bone Heat/BBW turun kelas ke heuristik jarak⁻⁴ untuk mesh >1.500 vertex — praktis selalu pada mesh produksi.
9. **REN-08/MAT-05 (Tinggi)** — Color management divergen 3 jalur (AgX CPU vs toon gamma-2.2 vs Reinhard wavefront); akar sama, kerjakan sekali.
10. **MOT-03 (Tinggi)** — Rigid satu `update(dt)` tanpa substep dan `dt` di-clamp senyap ke 0,05 (12 fps = slow-motion); scrub mundur memberi pose salah.

## 2. Metodologi, versi, perintah, batas audit

### 2.1 Versi acuan

| | Versi | Bukti |
|---|---|---|
| Blender | **v5.3.1** (tag stabil), commit `6dba84d904e6d8ed72ba6c96396bd0417bf821b5`, 2026-12-07 | `[terukur]` `git -C <clone> rev-parse HEAD` → `6dba84d904e6d8ed72ba6c96396bd0417bf821b5` |
| Blender main @2026-12-11 (pin audit GP sebelumnya) | `065ab41fcccc5451775000235a745af0d48f4cb2` (+33 commit di atasnya saat dicek) | `[terukur]` GitHub compare API: `ahead=33`, satu-satunya perubahan GP = fix Time Offset |
| Aetheria | HEAD `255189e65c4821c605857990cd7555ccdb6c9923` (2026-12-14) `[terukur]` `git log -1` | Audit kode dari working tree HEAD tersebut; eksperimen Cargo hanya di salinan scratch (lihat 2.3) |

### 2.2 Cara mengambil source Blender

```text
[terukur] git clone --depth 1 --branch v5.3.1 --filter=blob:none --sparse \
            https://github.com/blender/blender <scratch>/blender-audit
[terukur] git sparse-checkout set source/blender/{blenkernel,bmesh,geometry,blenlib,
            modifiers,nodes,draw,io,compositor,shader_fx,makesdna} \
            source/blender/editors/{grease_pencil,sculpt_paint,armature,animation,space_action} \
            intern/cycles/{kernel,scene,util}
```

Path Blender di luar sparse set di atas (mis. `source/blender/gpu`, `editors/space_sequencer`, `editors/space_clip`, `blenloader`) ditandai **tidak terverifikasi (di luar sparse)** — bukan diasumsikan.

Binary Blender tidak terpasang di mesin audit (`blender` tidak ada di PATH) [terukur]. Portable resmi `blender-5.3.1-windows-x64.zip` diunduh untuk probe headless `blender -b -P` (hasilnya dicatat per temuan bila berhasil; bila gagal, semua perbandingan adalah algoritma [dibaca]).

### 2.3 Perintah yang dijalankan `[terukur]`

```text
# Salinan scratch (git archive HEAD → zip → Expand-Archive, 2472 file):
cargo check --workspace --tests        # SELESAI: EXIT=0, 17m32s, hanya warning (Lampiran A)
# Tanpa --release. Tidak ada dua perintah Cargo bersamaan. Sub-agent hanya membaca/mencari.
```

### 2.4 Batas audit

- Fokus hanya alur: **bikin aset → animasi → SFX/audio → render berkualitas**. UI/kosmetik = satu baris di lampiran.
- Pemilik domain mengikuti `docs/ARCHITECTURE.md` §routing: geometry=`core/geometry`, conditioning (repair/remesh/UV)=`core/conditioning`, rigging=`core/rigging`, motion=`core/motion`, material=`core/material`, render-cpu=`core/render-cpu`, render-gpu=`core/render-gpu` (pure-leaf), audio=`core/audio` + tool di `core/llm-runtime`, scene/compositor/export=`core/scene-core`.
- Klaim di `LAPORAN-STATUS-PARITAS-*.md` (root) diperlakukan sebagai **klaim yang harus diverifikasi**, bukan bukti.
- working tree saat audit: 7 file GP termodifikasi (kini sudah ter-commit di HEAD `255189e6`) + untracked `benchmarks/gp_parity/`, `core/scene-core/tests/gp_parity_harness.rs` — audit Bagian A–B tidak bergantung pada file untracked tersebut kecuali dinyatakan.

## 3. Inventaris (tahap 1) `[terukur]`

Diukur 2026-12-14 dari working tree Aetheria (PowerShell `Get-ChildItem -Recurse` + `Measure-Object -Line`; atribut test via `Select-String '#\[test\]'`):

| Crate / area | File `.rs` | LOC `.rs` | Atribut `#[test]` | Catatan pemilik |
|---|---:|---:|---:|---|
| `core/geometry` | 296 | 138.488 | 778 | kernel mesh, boolean, sculpt, curves, modifiers, nodes, GP |
| `core/scene-core` | 79 | 56.301 | 256 | UnifiedScene, depsgraph, compositor, sequencer, GP datablock, video export |
| `core/llm-runtime` | 189 | 50.218 | 229 | agent tools (di luar alur fokus selain tool audio/GP) |
| `core/rigging` | 95 | 38.464 | 124 | RigSystem, IK, skinning, `d2/` Rigged-2D |
| `core/motion` | 60 | 29.849 | 121 | timeline/F-Curve, Jolt, XPBD, particles |
| `core/conditioning` | 79 | 26.986 | 45 | repair, remesh, UV pack (via bridge scene-core) |
| `core/render-cpu` | 59 | 23.636 | 62 | BVH4, path_cycles, fast_eevee, GP rasterizer |
| `core/material` | 37 | 21.292 | 50 | MaterialGraph IR + evaluator (104 KB satu file) |
| `core/render-gpu` | 36 | 12.907 | 56 | wgpu GbufferPipeline, GP passes, CSM |
| `core/studio-host` | 30 | 7.318 | 18 | host Tauri/Studio |
| `core/audio` | 0 (`.py`) | 3.607 baris Python | 2 file test Python | **Bukan crate Rust**: `voicebox_engine.py` 2.006, `sfx_engine.py` 856, `storyboard_mixer.py` 298, `mixing_engine.py` 109, `preview_engine.py` 83 |
| `apps/src` (TS/TSX) | 265 | 47.231 | — | UI Studio (di luar fokus, kecuali wiring GP/audio) |

File terbesar (indikasi fungsi raksasa, Bagian B): `core/scene-core/src/compositor/dag.rs` 350 KB, `grease_pencil/mod.rs` 227 KB, `compositor/algos.rs` 147 KB, `sequencer/strips.rs` 138 KB, `rigging/.../skinning.rs` 137 KB, `geometry/.../sculpt.rs` 117 KB, `geometry/src/nodes/graph.rs` 105 KB, `material/.../evaluator.rs` 105 KB, `geometry/src/nodes/eval_volume.rs` 104 KB, `motion/.../interpolation.rs` 92 KB [terukur, `Sort-Object Length -Descending`].

Status pakai-tidaknya modul per crate (Bagian B) diisi dari sub-audit internal.

## 4. Matriks paritas per crate (Bagian A)

Status: **Setara / Sebagian / Belum ada / Salah**. Semua baris `[dibaca]` kecuali dinyatakan lain. Keenam domain (geometry, rigging, motion, material, render, audio) terisi dari sub-audit per domain.

### 4.1 Material (`core/material`) — sub-audit selesai

Sensus: Blender 100 berkas `nodes/shader/nodes/*.cc`, **106** `register_node_type_sh_*`; Aetheria **103** varian `NodeOp` (`ir.rs:616`), ±13 kustom non-Blender — jumlah mirip ≠ paritas.

| Fitur | Blender ref | Aetheria ref | Status |
|---|---|---|---|
| Principled inti (Base/Metallic/Rough/α) | `node_shader_bsdf_principled.cc:node_declare` socket 0–4,7 | `ir.rs:1112` 7 field; evaluator hanya ambil base+emission | Sebagian; **Salah utk input terhubung** (MAT-01) |
| SSS / Transmission / Coat / Sheen / Specular-IOR / Aniso / ThinFilm / Normal+CoatNormal | `node_shader_bsdf_principled.cc:node_declare:81-343` | tidak ada field (data glTF di `geometry/mesh.rs` terputus) | **Belum ada** (shading) |
| BSDF lain (Diffuse…Hair) | `node_shader_bsdf_*.cc` | `ir.rs:1149-1226`; Metallic/EeveeSpecular/SSS mandiri tidak ada; semua → `BsdfColor` | Sebagian |
| Tekstur inti (Noise/Voronoi/Gradient/Magic/WhiteNoise) | `node_shader_tex_*.cc` | `ir.rs:1012-1055` | Sebagian |
| Brick/Checker/Wave/Gabor/Environment | `node_shader_tex_brick.cc` dst. | hardcoded di `NoiseKind`, Checker/Environment **tidak ada NodeOp** | **Belum ada / Sebagian** (MAT-03) |
| Image Texture (UDIM/seq/mipmap/alpha) | `node_shader_tex_image.cc`; `image.cc:BKE_image_get_tile` | `ir.rs:305` buffer RGB tertanam saja | Sebagian (MAT-06) |
| Math/VectorMath/Mix/ColorRamp | `node_shader_{math,vector_math,mix,…}.cc` | `ir.rs:837-952` katalog terluas Aetheria | Setara (katalog) |
| Bake (jenis+pass filter+margin) | `DNA_scene_types.h:523-592` eBakeType/eBakePassFilter | `baking/maps.rs:23-63` (geometri/transfer; pass filter tidak ada) | Sebagian (MAT-04) |
| Color mgmt + AgX | OCIO config — di luar sparse | 3 jalur divergen (MAT-05/REN-08) | Sebagian, divergen |
| Eksekusi GPU dari graf | `source/blender/gpu` — di luar sparse | `wgsl.rs:336 compile_graph_wgsl` hanya dipanggil test-nya sendiri | **Salah** (klaim ≠ ter-wire, MAT-02) |
| Node konteks (Geometry/LightPath/UVMap/VertexColor…) | `node_shader_{geometry,light_path,…}.cc` | aproksimasi konteks-bake; Tangent/UVMap/VertexColor/Particle tidak ada | Sebagian (MAT-07/08) |

### 4.2 Render (`core/render-cpu` + `core/render-gpu`) — sub-audit selesai

Catatan struktur v5.3.1: `compositor/operations/*` tidak ada lagi — census di `nodes/composite/*.cc` (89 berkas) + `compositor/` (206 berkas); EEVEE di `draw/engines/eevee` (221 berkas) [terukur].

| Fitur | Blender ref | Aetheria ref | Status |
|---|---|---|---|
| Path tracing CPU (bounce/RR/MIS) | `cycles/kernel/integrator/path_state.h`, `sample/mis.h` | `trace.rs:182,917`, `sampling.rs:86`, bounce per kelas `scene.rs:1300` | Sebagian besar setara (RR linear vs `sqrt(reduce_max)` kecil) |
| MNEE caustics | `integrator/mnee.h` | photon map `caustics.rs` | **Tidak ada** (REN-01) |
| Path guiding | `integrator/guiding.h` (OpenPGL) | `guiding.rs` field ada, **tidak di-sample** | Tidak terhubung (REN-02) |
| Lights CPU | `kernel/light/light.h` 5 jenis + triangle | 5 jenis analitik; mesh emissive bukan sumber NEE | Sebagian (REN-03) |
| Lights/shadow GPU | EEVEE clustered + virtual shadow paging | `extra_lights[8]`, shadow maks 5, CSM 3×1024², point 1 VP 110° | Sebagian (REN-06) |
| Shadows CPU | `shade_shadow.h` | loop maks 8 hit → hitam (`sampling.rs:374,410`) | Sebagian |
| GI CPU | diffuse/glossy/transmission bounce + Fast-GI | bounce nyata; Fast-GI AO belum | Sebagian besar setara |
| GI/RT GPU | lightprobes + Hi-Z raytrace + temporal denoise | SSGI/SSR screen-space linear, settings default 0 | Sebagian (REN-05) |
| Volume CPU/GPU | `volume_stack.h` equiangular/VDB | homogeneous + grid box; froxel default off | Sebagian |
| Denoise | OIDN asli + OptiX (`util/openimagedenoise.h`) | tiruan OIDN pure-Rust, aux specular-albedo tidak dihasilkan | Sebagian (REN-04) |
| Passes/AOV/EXR | `kernel/types.h` 56 `PASS_*`, multilayer | registry 56; writer EXR 19 channel; GPU readback 5 buffer | Sebagian (REN-07) |
| Compositor | 89 node composite | 111 varian CPU; backend GPU hanya 6 op; `StringToImage`/`MovieClip` absent | Sebagian |
| Video/output | `DNA_scene_types.h:339` PNG/JPEG/JP2/WebP/AVIF/DPX/TIFF/EXR/FFmpeg | MP4/MKV/MOV/WebM × codec mastering; still PNG/TIFF/EXR | Sebagian |
| Color mgmt AgX | `scene.cc:260` default `"AgX"` satu jalur | CPU AgX eksak; GPU toon custom, medoid opt-in, wavefront Reinhard | Sebagian, **divergen** (REN-08) |
| GPU path tracer | CUDA/OptiX/HIP/Metal megakernel | wavefront v1 diffuse-only tanpa BVH; selector `cycles_gpu` masih error | Parsial, yatim |

### 4.3 Rigging (`core/rigging`) — sub-audit selesai

Wiring produksi ada (`types.rs:182`, `evaluation.rs:949-953,1087-1093`), tetapi banyak kernel K-RIGx hanya hidup di level crate (RIG-02/08).

| Fitur | Blender ref | Aetheria ref | Status |
|---|---|---|---|
| Armature/bone model | `DNA_armature_types.h:302-344` Bone+bPoseChannel terpisah + EditBone | `skeleton.rs:299` model tunggal | Sebagian |
| Roll → rest matrix FK | `armature.cc:2257-2273` `arm_mat` dari `vec_roll_to_mat3` | roll disimpan, **tidak dilipat** ke `evaluate_world_poses` | **Salah** (RIG-01) |
| Inherit scale 6 mode + hinge | `DNA_armature_types.h:179-192`, `armature.cc:2283` | `skeleton.rs:572` aproksimasi Gram-Schmidt | Sebagian |
| Bone collections hierarkis | `bone_collections.cc:117` parent_index | `skeleton.rs:881` flat Vec | Sebagian |
| LBS | `armature_deform.cc:112` vgroup tak terbatas | `skinning.rs:15` batas kaku `[usize;4]` | Sebagian |
| DQS (+scale/shear) | `armature_deform.cc:159-194,455` pivot-DQ | rigid saja di produksi; scaled yatim | Sebagian (RIG-02) |
| Envelope / B-Bone segmen di skinning | `armature_deform.cc:55-210` | kernel ada, 0 caller di scene-core | Sebagian |
| Armature modifier (mask/influence/stack) | `DNA_modifier_types.h:850` | `SkinBinding` tanpa mask; `evaluate_deform_stack` tak terhubung | **Belum ada** (jalur produksi) |
| Auto weights Bone Heat | `meshlaplacian.cc:335,624` Eigen sparse, multi-segment | >1500 vert → heuristik inverse-quartic | Sebagian (RIG-05) |
| IK standar (pole/stretch/stiffness) | `DNA_constraint_types.h:744-775`; solver `BIK_*` (di luar sparse: tidak terverifikasi) | FABRIK + Euler pasca-solve | Sebagian (RIG-07) |
| iTaSC | `ikplugin/` tidak terverifikasi (di luar sparse) | 1 effector, pole diabaikan, orientasi ke pra-solve | Sebagian |
| Spline IK | `armature_update.cc:210-248` curve+anim-path | polyline statis, cache = tanggung jawab pemanggil | Sebagian |
| Katalog constraint (30 valid) | `DNA_constraint_types.h:96-139` | 26 varian; hilang 6+ | Sebagian |
| Urutan stack + own/tar space | `DNA_constraint_types.h:679-695` | stack direkonstruksi default (RIG-03) | **Salah** |
| Shape keys (relative/absolut/mask) | `key.cc:705-935` | kernel benar; produksi `apply_in_place(None)` + clamp(0,1) | Sebagian (RIG-06) |
| Drivers | `fcurve_driver.cc:1149` ekspresi `BLI_expr_pylike_eval` | tanpa ekspresi; target shape-key dibuang | Sebagian (RIG-04) |
| Pose library | `pose_lib_2.cc:679` asset Action blend −1..1 | di luar `RigSystem`, clamp 0..1, 0 caller | Sebagian/yatim (RIG-08) |

### 4.4 Motion (`core/motion` + scene-core) — sub-audit selesai

Bukti negatif terukur: `rg -i -w "retarget|mocap"` pada seluruh sparse Blender = 0 hit [terukur].

| Fitur | Blender ref | Aetheria ref | Status |
|---|---|---|---|
| F-Curve interp 13 mode + easing 4 | `DNA_curve_enums.h:200-226` | `interpolation.rs:48-75` persis 13+4 | **Setara** |
| Handle types | 6, `h1/h2` independen `DNA_curve_types.h:95` | 5, satu per keyframe | Sebagian (MOT-05) |
| FModifier jenis (8) & urutan eval | `DNA_anim_enums.h:24-38`; `fcurve.cc:2407` | 8 identik, urutan sama | Setara (hitungan) |
| Sub-semantik FModifier (FnGen/Cycles/Stepped) | SIN/COS/TAN/SQRT/LN/SINC; Cycles per-sisi+Mirror | Sine/Square/Triangle/Sawtooth; Cycles 1 mode | Sebagian (MOT-04) |
| Drivers | `fcurve_driver.cc:1113` Python/simple-expr, 5 var-type | aritmetika aman, tanpa scripting (disengaja) | Sebagian |
| NLA blend 5 mode | `DNA_anim_enums.h:374-380` | `overlay.rs:405` identik | Setara |
| NLA extend (Hold/HoldForward) | `anim_sys.cc:817-872` clamp kedua ujung | HoldForward loop tak berujung + hold sebelum strip pertama | **Salah** (MOT-01) |
| Layered Action 5.x | `DNA_action_types.h:1217-1396` Layer/Strip/slot bertipe | `ActionClip` 1 range + map slot string | Sebagian (MOT-06) |
| Rigid body | Bullet, substeps=10, pointcache `rigidbody.cc:1158,2265` | reimplementasi Rust "Jolt-like", 1× `update(dt)`, dt clamp 0,05 senyap | Sebagian (MOT-03) |
| Cloth | implisit, `stepsPerFrame=5` (`sim/` di luar sparse) | XPBD compliance; mesh-collision post-pass terpisah | Sebagian |
| Soft body / particles / hair | `softbody.cc`, `DNA_particle_types.h:80` | spring-mass, Newtonian+sub-emitter, XPBD strands | Sebagian |
| Fluid liquid/gas | Mantaflow FLIP/APIC, mesh Improved/Union (extern di luar sparse) | FLIP/APIC sendiri, surface-nets, tanpa `.vdb` | Sebagian (MOT-08) |
| Point cache | typed + disk ZSTD `DNA_pointcache_types.h:25-84` | generic numeric + JSON; hanya cloth dikonsumsi `evaluate_at` | Sebagian (MOT-02) |
| Mocap BVH / camera solve / retarget | BVH importer & space_clip di luar sparse → tidak terverifikasi; retarget **tidak ada** di Blender core | kernel BVH/NCC/PnP/retarget ada, **0 pemanggil produksi** | Terisolasi (MOT-07) |
| Wiring `evaluate_at` | depsgraph sim+cache per frame | hanya cloth-cache + rigid-delta + AnimData/camera yang disampling | **Salah klaim wiring** (MOT-02) |

### 4.5 Geometry + Conditioning — sub-audit selesai

Census `[terukur]`: Blender 94 berkas `MOD_*.cc`, 87 opname BMesh (`bmesh_opdefines.cc`); Aetheria 42 varian `ModifierKind`, 100 `pub fn` di `core/model/ops/`, 34 varian `SculptMode`. **Laporan paritas GEOMETRY hilang dari root** (3 file yang dirujuk indeks tidak ada) — persentase 81,2%/85% di `LAPORAN-STATUS-PARITAS.md:15` **tidak terverifikasi** dan tidak dipakai di laporan ini.

| Fitur | Blender ref | Aetheria ref | Status |
|---|---|---|---|
| Primitif | `bmesh_opdefines.cc:2286-2536` (icosphere subdivisi rekursif) | `create.rs:94` `"ico_sphere"` dipetakan ke UV sphere 12×8 | Sebagian; ico **Salah** |
| Boolean | `GEO_mesh_boolean.hh:23` Solver MeshArr/Float/Manifold | float BVH + perturbasi, exact hanya fallback | Sebagian (GEO-01) |
| Bevel | `bmesh_bevel.cc:8239` (profile-curve, spread, vmesh…) | clamp segmen 1–8; prism abaikan profile/weights | Sebagian |
| Subdivision | `DNA_modifier_types.h:260` crease per-edge, adaptive, renderLevels | clamp level 3 di stack; crease = ambang 55° global | Sebagian (GEO-02) |
| Remesh voxel | `mesh_remesh_voxel.cc:186` OpenVDB | **dua** remesher (geometry Surface-Nets + conditioning SDF/Freudenthal) | Sebagian + duplikasi (GEO-04) |
| Retopo/Quadriflow | `MOD_remesh.cc:54` DualCon | pairing segitiga→quad di atas topologi lama | Sebagian |
| UV unwrap/pack | `uv_parametrizer.cc:28` SLIM; `uv_pack.cc:30` UVPhi | LSCM/ABF+MaxRects geometry **dan** ARAP+MaxRects conditioning | Sebagian + duplikasi |
| Modifier stack | 94 berkas `MOD_*.cc` | 42 varian | Sebagian (GEO-06) |
| Curve/Surface/Text | `DNA_curve_types.h:151` Nurb U×V, VFont outline | evaluator 1D stateless; teks bitmap 5×7 per-piksel box | Sebagian/**Belum ada** patch (GEO-08) |
| Sculpt/dyntopo | `DNA_brush_enums.h` seri 1–35 (Trim/Scrape/…) | 34 mode; dyntopo **menghapus UV/warna** saat split | Sebagian (GEO-05) |
| Import | PLY/FBX/USD/Alembic lengkap | `.glb/.obj/.stl` saja, cap 32 MiB/200k faces; OBJ buang vt/vn | Sebagian (GEO-03) |
| Export | USD/Alembic/PLY/OBJ/STL | glb/obj/stl/3mf/step; `.blend` via binary Blender eksternal | Sebagian |
| Validasi mesh | `mesh_validate.cc:918` cek+repair | `invariants.rs:50` compute saja (deteksi) | Sebagian |
| Decimate | 3 mode Collapse/Unsubdiv/Dissolve | hanya Collapse-QEM, ratio ≥0,05 | Sebagian (GEO-06) |

### 4.6 Audio (`core/audio` Python + tool llm-runtime + mux scene-core) — sub-audit selesai

Blender tidak punya TTS/sintesis di `blenkernel` (pemutaran via Audaspace, `sound.cc`); strip VSE **tidak terverifikasi (di luar sparse)**. Aetheria melampaui Blender di sintesis, tetapi tertinggal di mastering/mixing final.

| Aspek | Aetheria | Blender (sparse) | Status |
|---|---|---|---|
| TTS | Kokoro ONNX EN + Edge ID/EN + VoxCPM2 remote (`voicebox_engine.py`), batch, dependensi tak terpin | tidak ada TTS | Berlebih, rapuh (AUD-04) |
| SFX/BGM prosedural | 19 kategori + 9 mood, sine/noise 48 kHz (`sfx_engine.py`) | tidak ada sintesis | Berlebih (setara+) |
| Ducking | ada di `storyboard_mixer.py` (tak terhubung); mux MP4 hanya `amix` | strip VSE tidak terverifikasi | **Salah klaim** (AUD-01) |
| Loudness mastering | klaim −14 LUFS; implementasi peak-limiter −1 dB, tanpa ukur LUFS/true-peak | limiter Audaspace, tanpa klaim LUFS | **Salah klaim** (AUD-02) |
| Mixdown | 3 jalur paralel (Python storyboard / Rust sequencer yatim / ffmpeg mux) | `BKE_sound_mixdown` satu jalur (`sound.cc:806`) | Terfragmentasi (AUD-03) |
| Sinkron timeline | durasi scene dari WAV, cue frame/fps — nyata | seek `start/fps` (`sound.cc:822`) | Sebagian setara |
| Lip-sync | RMS nyata; fallback `.words.json` = konstanta 0,25/0,82/0,05 | tidak terverifikasi | Sebagian (AUD-05) |
| Pitch/3D playback | pitch hanya utterance Edge; pitch-keys/3D Rust tak terhubung ke MP4 | `AP_PITCH` per-frame, time-stretch, doppler (`sound.cc:1630,848`) | Sebagian |
| Output | WAV; MP4 AAC 192k/WebM Opus tanpa `-ar`/loudnorm/limiter | mixdown ke device Audaspace | Sebagian |

## 5. Temuan detail Bagian A (diurut severitas)

Format: `ID | Judul | Severitas | Crate pemilik`, lalu Blender/Aetheria dengan kutipan ≤15 baris, Selisih, Bukti, Dampak, Arah perbaikan. Temuan dikelompokkan per domain (§5.1 material, §5.2 render, §5.3 rigging, §5.4 motion, §5.5 geometry, §5.6 audio); severitas tercantum per temuan dan diringkas di §7.

### 5.1 Material

#### MAT-01 | Principled BSDF terpotong: 34 socket Blender → 7 field, dan field terhubung pun dibuang evaluator | Kritis | `core/material` (+geometry, render-gpu)
- **Blender** `nodes/shader/nodes/node_shader_bsdf_principled.cc:node_declare` (v5.3.1):
```cpp
sss.add_input<decl::Float>("Subsurface Weight"_ustr)      // :116
sss.add_input<decl::Vector>("Subsurface Radius"_ustr)     // :126
sss.add_input<decl::Float>("Subsurface Scale"_ustr)       // :134
sss.add_input<decl::Float>("Subsurface IOR"_ustr)         // :143
sss.add_input<decl::Float>("Subsurface Anisotropy"_ustr)  // :152
coat.add_input<decl::Float>("Coat Weight"_ustr)           // :244
```
- **Aetheria** `core/material/src/core/graph/ir.rs:1110-1126`, `evaluator.rs:2336-2341`:
```rust
Principled {
    base_color: NodeInput,
    metallic: Option<NodeInput>, roughness: Option<NodeInput>,
    ior: Option<NodeInput>, alpha: Option<NodeInput>,
    emission: Option<NodeInput>, emission_strength: Option<NodeInput>,
}
// evaluator.rs:
NodeOp::Principled { base_color, emission, emission_strength, .. } => CompiledOp::BsdfColor { color: lower_in(base_color),
```
- **Selisih:** tidak ada field Diffuse Roughness, Thin Wall, Normal, Coat Normal, Tangent, SSS×5, Specular IOR Level/Tint, Anisotropic×2, Transmission×3 (+dispersion), Coat×5, Sheen×3, Thin Film×2. `metallic/roughness/ior/alpha` terhubung **diabaikan diam-diam** (`..`) — graf ala Blender terbake salah tanpa error. Field glTF di `geometry::Material` (`mesh.rs:45-65`) terputus: tidak diisi graf dan 0 konsumen di `render-gpu/src`.
- **Bukti:** kutipan di atas `[dibaca]`; LAPORAN-SHADING l.22 mengakui exporter belum membawa faktor ekstensi.
- **Dampak:** render — kulit (SSS), kaca (transmission/dispersion), cat (coat), kain (sheen) tak dapat diekspresikan; aset glTF KHR kehilangan tampilan saat dirender.
- **Arah perbaikan (L; [CHECK] untuk field tak-terpakai = S):** lengkapi field IR → `OutputSlots` → parameter render; jangan buang input senyap.

#### MAT-02 | WGSL compiler graf tidak ter-wire; op prosedural inti ditolak | Tinggi | `core/material`, `render-gpu`
- **Aetheria** `core/material/src/core/graph/wgsl.rs:1-17`: *"Unsupported ops (Noise/Cells/Warp/patterns/Sdf/WearMask/ImageTexture/Raycast/LightInfo/IesLight/WhiteNoise/Magic/Noise4d/VectorCurves/tangent/geometry-info context nodes) return a `[CHECK]` error … those remain on the CPU bake path"*.
- **Selisih:** `compile_graph_wgsl` (`wgsl.rs:336`) hanya dipanggil definisi + re-export `lib.rs:50` + 3 test; grep repo: 0 pemanggil produksi. Graf prosedural tidak pernah tampil langsung di GPU — wajib bake CPU dulu.
- **Bukti:** grep `compile_graph_wgsl` `[dibaca]`; header modul di atas.
- **Dampak:** aset→render — pemutus utama rantai "graf → render".
- **Arah perbaikan (L):** wire ke pipeline render per-fragment; atau turunkan klaim laporan (S, dokumentasi).

#### MAT-03 | Brick/Checker/Wave/Gabor/Environment hilang atau hardcoded satu-angka | Tinggi | `core/material`
- **Blender** `node_shader_tex_brick.cc:sh_node_tex_brick_declare`: Color1 `:41`, Mortar `:47`, Mortar Size `:57`, Brick Width `:81`, Row Height `:87`, output Color+Factor `:93-94`.
- **Aetheria** `evaluator.rs:705-714`: `NoiseKind::Wave => wave_3d(px,py,pz,2.5,*octaves,*seed)`, `Gabor => gabor_2d(…,0.45,1.2,…)`, `Brick => brick_2d(px,py,0.08,*seed)`.
- **Selisih:** tanpa warna mortar/bias/squash, tanpa direction/profile Wave, tanpa freq/anisotropy Gabor; Checker/Environment tanpa NodeOp material (Checker hanya di compositor/geometry — owner salah). Semua node satu output vs Color+Factor Blender.
- **Bukti:** kutipan `[dibaca]`; census `tex_*.cc`=14 berkas vs 6 NodeOp tekstur khusus Aetheria.
- **Dampak:** aset — material prosedural parametrik tak dapat dibangun di graf.
- **Arah perbaikan (M):** NodeOp baru dengan input Blender, kernel tetap `noise3d` di `core/material`.

#### MAT-04 | Bake pass filter Cycles tidak ada | Tinggi | `core/material` (+`render-cpu`)
- **Blender** `makesdna/DNA_scene_types.h:580-592`: `R_BAKE_PASS_FILTER_{EMIT,DIFFUSE,GLOSSY,TRANSM,SUBSURFACE,DIRECT,INDIRECT,COLOR}`; `eBakeType` `:523-528` hanya 4 jenis DNA.
- **Aetheria** `baking/maps.rs:21-41`: peta geometri/transfer (Normal/AO/Curvature/Thickness/BentNormal/MatCap/…) — lebih kaya di sisi itu, tetapi konsep shading-pass tidak ada.
- **Selisih:** Combined/Diffuse/Glossy/Transmission/SSS + filter Direct/Indirect/Color tak dapat dihasilkan (butuh evaluasi shader path-traced di `render-cpu`, diakui LAPORAN l.28). Operator bake Blender di `editors/object` = **tidak terverifikasi (di luar sparse)**.
- **Dampak:** aset→render — tak bisa bake diffuse-final dari material kompleks.
- **Arah perbaikan (L):** di owner `render-cpu` (SVM) + `material` sebagai pemanggil.

#### MAT-05 | Color management 3 jalur divergen; jalur toon memakai gamma 2.2 | Tinggi | `material`, `render-gpu`, `render-cpu`
- **Aetheria** `core/render-gpu/src/shaders/toon.wgsl:149-166`: `pow(c,2.2)` untuk srgb↔linear (bukan piecewise sRGB) + `anime_filmic_tonemap` kurva ACES-fit (a=2.15,b=0.04,c=2.05,d=0.56,f=0.14).
- **Blender** `draw/intern/shaders/draw_colormanagement.bsl.hh:13,21`: `linearrgb_to_srgb` piecewise sejati.
- **Selisih:** `material/colorspace.rs:14-20` hanya Srgb/LinearRec709/ACEScg/ACES2065; OCIO subset di render-cpu; AgX GPU opt-in default `false` (`render_settings.rs:274`); bake meng-clamp HDR>1 ke 1 sebelum encode (`bake.rs:71-77`). Konfig OCIO Blender = tidak terverifikasi (di luar sparse). Lihat juga REN-08 (temuan sama dari sisi render — satu akar).
- **Dampak:** render — warna berubah antar jalur; QC numerik antar-backend mustahil.
- **Arah perbaikan (M):** satu owner CM (OCIO render-cpu paling lengkap), transfer piecewise, satu view transform kanonis per pipeline.

#### MAT-06 | ImageTexture hanya buffer RGB tertanam: tanpa alpha/UDIM/sequence/mipmap/path | Sedang-Tinggi | `core/material`
- **Blender** `node_shader_tex_image.cc:27-29,102-109`: output Color **dan Alpha**; `use_udim = ima->source == IMA_SRC_TILED && projection == SHD_PROJ_FLAT`; tile via `image.cc:BKE_image_get_tile`.
- **Aetheria** `ir.rs:303-321`: `pixels: Vec<[f32;3]>` (tanpa kanal alfa); `shader_math.rs:794`: Smart→Linear (tanpa piramida mipmap); Box tanpa blend (`evaluator.rs:1503`).
- **Selisih:** graf tak dapat mereferensikan file eksternal, tanpa `<UDIM>`/`$F`, tanpa alpha. Kapabilitas UDIM ada di painter (`paint.rs:1556+`), bukan di node.
- **Dampak:** aset — tekstur produksi 4K/UDIM/flipbook tak terhubung ke graf.
- **Arah perbaikan (S alpha+path; M token UDIM).**

#### MAT-07 | Node konteks = aproksimasi konteks-bake, menyimpang senyap | Sedang | `core/material`
- **Aetheria** `evaluator.rs:1393-1413`: Generated/Object = `position_obj` mentah (tanpa normalisasi bbox), Camera = `position_world`, Window = UV.
- **Selisih:** semantik Blender beda (Generated 0..1 bbox; LightPath per-refleksi; Wireframe barycentric). Pola sama diakui LAPORAN l.19 (LightPath=camera ray tunggal, HairInfo=0, Attribute 13 kind tertutup). Dokumentasi jujur, runtime tanpa penanda.
- **Dampak:** render/lookdev — pola salah skala tanpa error.
- **Arah perbaikan (S–M):** bawa bbox+barycentric ke `SurfaceSample`; tandai output aproksimasi di metadata.

#### MAT-08 | ±15 node Blender hilang; `OutputSlots` tanpa slot normal | Sedang | `core/material`
- Hilang: Mapping, Normal, Tangent penuh, UVMap, VertexColor, ParticleInfo, PointInfo, EeveeSpecular, SSS mandiri, Script, Squeeze, RadialTiling, LightAccumulation/Evaluation, ShadowRaycast, UVAlongStroke, OutputLight/Linestyle (grep `ir.rs` = 0) `[dibaca]`.
- `OutputSlots` (`ir.rs:1741-1754`) hanya `base_color, roughness, metallic, height, ao, emissive?, opacity?, aovs` — menghubungkan NormalMap ke output tak berpengaruh selain turunan ketinggian saat bake.
- **Dampak:** aset — impor graf gaya Blender kehilangan Mapping/UVMap (frekuensi pakai tertinggi).
- **Arah perbaikan (M; slot normal = S).**

### 5.2 Render

#### REN-01 | MNEE tidak ada; caustics hanya forward photon map | Tinggi | `core/render-cpu`
- **Blender** `intern/cycles/kernel/integrator/mnee.h`: *"Manifold Next Event Estimation … finding the point on the refractive surface(s) along the path to a light sample, which satisfies fermat's principle"* (solver Newton, maks 64 iterasi) `[dibaca]`.
- **Aetheria** `cpu/path/path_cycles/trace.rs:604-612`: query `caustic_map.estimate_radiance(...)` hanya di bounce difus; 6144 photon per lampu-caster ke spatial hash (`caustics.rs:95`) `[dibaca]`.
- **Selisih:** koneksi manifold tak-bias vs estimator kepadatan forward. Diakui LAPORAN K-REN4.
- **Dampak:** render — caustics kaca/air bising/bercak pada SPP produksi.
- **Arah perbaikan (L):** MNEE di integrator CPU; photon map sebagai fallback.

#### REN-02 | Path guiding dibangun, tidak pernah di-sample integrator | Sedang | `core/render-cpu`
- **Blender** `integrator/guiding.h:687-692`: bounce di-sample dari distribusi guiding (`SamplePDF`).
- **Aetheria** `cpu/path/guiding.rs:13-15`: *"Integrator sampling integration … is a follow-up"*; grep `guiding` di `path_cycles/` = 0, `GuidingField` di luar berkasnya = 0 `[dibaca]`.
- **Dampak:** render — config `guiding_enabled/weight` tanpa efek; interior tetap varians BSDF murni.
- **Arah perbaikan (M).**

#### REN-03 | Mesh emissive bukan sumber lampu (tidak ada triangle light sampling); LightTree yatim | Tinggi | `core/render-cpu`
- **Blender** `kernel/light/light.h:207`: `triangle_light_sample<...>(...)`.
- **Aetheria** `sampling.rs:100-107`: `LightSampler::build` hanya CDF `scene.lights` analitik; emissive hanya menyumbang bila jalur menabraknya (`trace.rs:599-602`); grep `triangle_light|mesh_light` = 0; `LightTree::build` hanya di test `[dibaca]`.
- **Dampak:** render — panel/jendela emissive sangat bising (kasus studio/interior utama).
- **Arah perbaikan (M).**

#### REN-04 | Denoise = tiruan OIDN pure-Rust, aux specular-albedo tidak dihasilkan | Tinggi | `core/render-cpu`
- **Blender** `intern/cycles/util/openimagedenoise.h`: `#include <OpenImageDenoise/oidn.hpp>` (OIDN asli + OptiX).
- **Aetheria** `cpu/post/oidn_denoise.rs:1-17`: *"Matches Intel OpenImageDenoise's structural recipe in pure dependency-free Rust"*, aux hanya albedo+normal; `specular_albedo` hanya nama registry (`passes.rs:67`) `[dibaca]`.
- **Dampak:** render — glossy/specular smear pada SPP rendah dibanding OIDN.
- **Arah perbaikan (S aux buffer; M backend OIDN opsional).**

#### REN-05 | EEVEE raytrace tanpa Hi-Z & temporal denoiser (GPU linear SSR; CPU 14 langkah) | Tinggi | `core/render-gpu` (+`render-cpu`)
- **Blender** `draw/engines/eevee/eevee_raytrace.hh`: *"ray generation, scheduling, tracing and denoising"* di atas Hi-Z buffer per-tile.
- **Aetheria** `pipeline/ssgi_ssr.rs:13-16`: linear screen-space march (`ssr_thickness_m`); CPU maks 14 langkah, roughness<0.35 (`fast_eevee.rs:962`) `[dibaca]`.
- **Dampak:** render — refleksi off-screen hilang, tepi pecah pada objek tipis.
- **Arah perbaikan (L):** Hi-Z pyramid + trace + reprojection history.

#### REN-06 | Batas keras GPU: 8 lampu ekstra, 5 shadow, CSM 3×1024², point-shadow 1 wajah 110° | Sedang | `core/render-gpu`
- **Blender** `eevee_shadow_page_allocate.bsl.hh`: virtual shadow mapping per-tile.
- **Aetheria** `csm_shadows.rs:7-10`: `CSM_CASCADE_COUNT=3`, `MAX_EXTRA_SHADOW_LIGHTS=5`, `SHADOW_ARRAY_SIZE=1024`; point VP tunggal (`csm_shadows.rs:129-140`); WGSL `extra_lights[8]` `[dibaca]`.
- **Dampak:** render — >8 lampu / omni light kehilangan bayangan separuh bola.
- **Arah perbaikan (M):** cube shadow point dulu (6 layer), clustered belakangan.

#### REN-07 | Registry pass 56 nama, populasi nyata hanya 19 channel EXR / 5 buffer GPU | Tinggi | `render-cpu` + `render-gpu`
- **Blender** `kernel/types.h:448-456`: 7 denoising passes dst.; film mengisi semua pass terpilih.
- **Aetheria** `cpu/post/encode.rs:805-833`: writer single-part uncompressed **19 channel**; `gbuffer_pass/types.rs:160-172` readback GPU hanya 5 buffer `[dibaca]`.
- **Selisih:** klaim laporan "61 PassType" keliru — aktual 56 di kedua sisi. Direct/indirect splits, motion, custom AOV, lightgroup, cryptomatte GPU belum terisi.
- **Dampak:** render/compositor — tak bisa grade per-closure/relight dari pass.
- **Arah perbaikan (M; EXR terkompresi = L).**

#### REN-08 | Color management divergen antar-backend (AgX vs anime/Reinhard/opt-in) | Tinggi | `render-gpu` (+`render-cpu` acuan)
- **Blender** `blenkernel/intern/scene.cc:260`: satu jalur OCIO, default `"AgX"`.
- **Aetheria:** CPU AgX EaryChow eksak; GPU toon kurva custom (`toon.wgsl:158-166`, lihat MAT-05); medoid AgX opt-in default `false`; wavefront Reinhard hard-coded (`wavefront.rs:236`) `[dibaca]`.
- **Dampak:** render — look preview GPU ≠ render final CPU.
- **Arah perbaikan (M):** satu otoritas kurva AgX (LUT bersama) + test paritas CPU↔GPU. Akar sama dengan MAT-05 — kerjakan sekali di owner color management.

### 5.3 Rigging

#### RIG-01 | Roll tidak dilipat ke komposisi pose — skin kehilangan rest-orientation | Tinggi | `core/rigging`
- **Blender** `blenkernel/intern/armature.cc:2266-2273`: `arm_mat = bone_mat(b) * arm_mat(b-1)` dibangun dari `vec_roll_to_mat3` (`DNA_armature_types.h:343-346`), `mul_m4_m4m4(r_bpt->rotscale_mat, parent_pose_mat, offs_bone)`.
- **Aetheria** `core/rigging/src/core/graph/skeleton.rs:1640-1651`:
```rust
let (wr, child_lin) = if b.hinge {
    ( local_r, Mat3::from_quat(local_r) * diag3(eff_scale), )
} else {
    ( (pw.world_rot * local_r).normalize(),
      inherited * Mat3::from_quat(local_r) * diag3(eff_scale), )
};
```
- **Selisih:** `evaluate_world_poses` tidak pernah memakai `rest_orientation()`/`vec_roll_to_mat3` untuk FK utama (hanya B-Bone); `skin_mat` tidak membawa twist roll (diakui `skeleton.rs:312-316`). Rig dengan roll≠0 terdeformasi salah di sekitar sumbu tulang.
- **Dampak:** animasi — pose hasil edit-bone Blender tidak dapat direproduksi.
- **Arah perbaikan (L):** refactor FK ke frame `arm_mat` per-bone; uji oracle roll→`skin_mat`.

#### RIG-02 | Produksi selalu DQS kaku — DqsScaled/CoR/deform-stack/B-Bone/envelope mati di UnifiedScene | Tinggi | `core/scene-core` + `core/rigging`
- **Blender** `blenkernel/intern/armature_deform.cc:127-137`: `accumulate_bbone(...)` memakai `bbone_deform_mats` per segmen dalam deform modifier.
- **Aetheria** `core/scene-core/src/unified_scene/evaluation.rs:1085-1093`: `build_skinned_mesh_data_with_poses(eval_poly, rig, &poses, &ent.forma_part, true)` — argumen selalu `true` (DQS rigid); DQS produksi hanya dari `world_rot` (`skinning.rs:1036`); `evaluate_dqs_skinning_scaled`, `evaluate_deform_stack` (`skinning.rs:1383`), `deform_point_bbone`, `compute_envelope_weights` = 0 caller di `core/scene-core/src` `[dibaca]` grep.
- **Selisih:** klaim K-RIG2/K-RIG9 "selesai" hidup di level kernel; skala bone non-uniform, B-Bone bend, envelope, multi-modifier tak terlihat di render/video.
- **Dampak:** animasi→render.
- **Arah perbaikan (S–M mode dispatch; M B-Bone):** field mode/stack di `RigSystem` + dispatch `evaluation.rs`.

#### RIG-03 | Urutan & metadata constraint stack dibuang saat evaluasi | Tinggi | `core/rigging`
- **Blender** `makesdna/DNA_constraint_types.h:681-695`: `ownspace/tarspace/enforce/name` per-constraint, dievaluasi sekuensial sesuai stack.
- **Aetheria** `core/rigging/src/core/graph/rig_scene.rs:130-141`:
```rust
let new_entries: Vec<RigConstraintEntry> = self.constraints.iter()
    .filter(|c| is_stack_evaluated_kind(c)).cloned()
    .map(|k| RigConstraintEntry::new(constraint_kind_name(&k), k)).collect();
```
- **Selisih:** hanya jenis stack yang dipertahankan, direkonstruksi `enabled=true, influence=1, spaces=World, constinv=None` — interleaving asli (IK→Copy→Limit) hilang (diakui laporan rigging sendiri).
- **Dampak:** animasi — rig sensitif urutan berubah hasil senyap; space/enabled per-constraint tak terungkapkan.
- **Arah perbaikan (M):** `Vec<RigConstraintEntry>` sebagai penyimpanan otoritatif + satu evaluator sekuensial.

#### RIG-04 | Drivers tanpa ekspresi; target shape-key driver dibuang; dua sistem driver paralel | Tinggi | `core/rigging` + `core/scene-core` + `core/motion`
- **Blender** `blenkernel/intern/fcurve_driver.cc:1149-1156`: `driver_get_variable_value(...)` lalu `BLI_expr_pylike_eval(expr, vars, ...)`.
- **Aetheria** `core/rigging/src/core/graph/rig_scene.rs:152-161`: hasil driver ditulis ke `banks_clone` yang kemudian dibuang; `DriverInstance` (`driver_system.rs:127-138`) hanya `variables+combination+scale+offset` — tanpa ekspresi; snapshot sekali (driver berantai baca nilai basi). Produksi memakai sistem driver `core/motion` (`evaluation.rs:788-795,943-945`) — dua sistem untuk domain sama.
- **Dampak:** animasi — corrective shape key via driver rigging tidak pernah muncul di render.
- **Arah perbaikan (M buang clone-discard+iterasi konvergen; L evaluator ekspresi sandboxed).**

#### RIG-05 | Bone Heat/BBW turun kelas senyap di atas 1.500 vertex | Tinggi | `core/rigging`
- **Blender** `editors/armature/meshlaplacian.cc:335-342`: `EIG_linear_solver_solve` (Eigen sparse, ukuran berapa pun) + sumber multi-segment B-Bone `:720-722`.
- **Aetheria** `core/rigging/src/core/deform/skinning.rs:319-326`:
```rust
if n > 1500 {
    return Ok(positions.iter().enumerate().map(|(vi, &p)| {
        let scored = compute_heat_auto_weights(p, vnormals[vi], &sources, 1e-4, 0.0, 4);
```
- **Selisih:** mesh karakter produksi praktis selalu >1500 vert → yang berjalan heuristik jarak⁻⁴, bukan heat equilibrium; BBW loop tripel dense `LᵀL` lalu fallback sama.
- **Dampak:** animasi — klaim K-RIG10/11 "SELESAI" tak berlaku pada ukuran produksi; lekukan siku/jari salah bobot.
- **Arah perbaikan (L solver sparse; M preconditioned CG tanpa dense).**

#### RIG-06 | Shape keys: timeline & vgroup-mask tak terhubung; ekstrapolasi negatif mati | Tinggi | `core/rigging` + `core/scene-core`
- **Blender** `blenkernel/intern/key.cc:705-713,916-920`: `curval` per-key × per-vertex weights dari vertex group.
- **Aetheria** `core/scene-core/src/unified_scene/evaluation.rs:980-991`: filter `.clamp(0.0,1.0) > 1e-6` + `bank.apply_in_place(&mut pos_buf)` (= mask `None`, `shapekeys/mod.rs:770-772`); `evaluate_timeline` 0 caller di scene-core `[dibaca]`.
- **Dampak:** animasi — KEY_NORMAL absolut, morph per-vgroup, overshoot negatif hilang di render (bekerja di unit test kernel).
- **Arah perbaikan (S):** filter `abs(weight)>eps`, `apply_in_place_masked`, `evaluate_timeline` per-frame.

#### RIG-07 | iTaSC abaikan pole & orientasi ke pose pra-solve; stiffness IK = follow-factor Euler | Sedang-Tinggi | `core/rigging`
- **Blender** `DNA_constraint_types.h:758-766`: `poletar/polesubtarget/poleangle/weight/orientweight`; solver tree `armature_update.cc:857,1012` (`BIK_init_tree/execute_tree`); internal `ikplugin/` **tidak terverifikasi (di luar sparse)**.
- **Aetheria** `core/drivers/constraints.rs:937-949`: dispatch iTaSC tanpa argumen pole; task orientasi menarget `orig_tip_rot` pra-solve (`ik_itasc_skeleton.rs:103,126`); FABRIK stiffness/lock = clamp Euler pasca-solve (`constraints.rs:1114-1128`).
- **Dampak:** animasi — siku flip antar-solver; kontrol orientasi tangan tak setara.
- **Arah perbaikan (M pole task; L stiffness per-DOF in-solver).**

#### RIG-08 | Kernel yatim: PoseLibrary di luar RigSystem; weight-paint produksi duplikasi inline | Sedang | `core/rigging` + `core/scene-core`
- **Blender** `editors/armature/pose_lib_2.cc:679-688`: asset Action, `blend_factor` −1..1 (negatif = subtract pose).
- **Aetheria** `core/rigging/src/core/graph/pose_library.rs:61-68`: `blend.clamp(0.0,1.0)`; `RigSystem` tanpa field pose library; 0 caller di scene-core. Paralel: `weight_paint_stroke` (`skinning.rs:1979`) tidak dipakai jalur Studio — `lookdev.rs:168-199` implementasi inline Mix-saja.
- **Dampak:** animasi — pose library & mode brush (Add/Sub/Blur/Smear) tak terekspos di viewport.
- **Arah perbaikan (M pose library di RigSystem blend −1..1; S lookdev→kernel).**

### 5.4 Motion

#### MOT-01 | NLA `HoldForward` menyimpang di kedua ujung strip | Tinggi | `core/motion`
- **Blender** `blenkernel/intern/anim_sys.cc:864-872`: sesudah strip, `ctime` di-clamp ke `estrip->end` untuk HOLD **dan** HOLD_FORWARD (`:845-847`); sebelum strip pertama hanya HOLD yang hold (`:820-822`).
- **Aetheria** `core/motion/src/core/timeline/overlay.rs:669-676`:
```rust
    if played > total {
        match strip.extend_mode {
            NlaExtendMode::Hold => played = total,
            NlaExtendMode::HoldForward => {}
            NlaExtendMode::Nothing => return None,
        }
    }
    let _ = past_end;
```
- **Selisih:** `HoldForward` membiarkan `played % cycle` loop tak berujung sesudah `end_s`; sebelum strip pertama ia diperlakukan sama dengan Hold (`overlay.rs:641-646`). Pose salah tanpa error.
- **Bukti:** `[dibaca]` `anim_sys.cc:798-872`, `DNA_anim_enums.h:384-390`, `overlay.rs:638-688`.
- **Dampak:** animasi — clip HoldForward muncul sebelum mulai dan berulang sesudah selesai.
- **Arah perbaikan (S):** sebelum-start hanya Hold yang hold; sesudah-end clamp untuk Hold|HoldForward; test oracle antar-strip.

#### MOT-02 | `evaluate_at` tidak mengonsumsi particle/softbody/hair/volume; stepping produksi parsial | Tinggi | `core/scene-core` + `core/motion`
- **Aetheria** `core/scene-core/src/video_export.rs:624-632`:
```rust
        // Step live physics & XPBD cloth deterministically between frames if enabled
        if frame_idx > 0 {
            if scene.jolt_character.is_some() || scene.jolt_ragdoll.is_some() {
                let _ = scene.step_jolt_physics(1, dt, Vec3::ZERO);
            }
            if !scene.active_cloths.is_empty() {
                let _ = scene.step_cloth(t, 1, dt);
            }
        }
```
- **Selisih:** klaim wiring particle/softbody/hair/volume di laporan PHYSICS tidak terbukti: `evaluate_at` hanya sampling AnimData/drivers/camera (`evaluation.rs:747-803`), cloth point-cache (`1074-1084`), rigid delta, ragdoll. `attach_volume_sim/step_softbody/...` hanya muncul di test `[dibaca]` grep. Sistem yang di-attach tidak muncul di render manapun kecuali pemanggil men-step manual.
- **Dampak:** animasi — "attach = tampil" tidak berlaku untuk 4 subsistem.
- **Arah perbaikan (M):** konsumsi semua state sim di `evaluate_at` + stepping otomatis per-frame, atau turunkan klaim laporan.

#### MOT-03 | Rigid tanpa substep loop & dt di-clamp senyap; scrub mundur salah pose | Tinggi | `core/motion`
- **Blender** `blenkernel/intern/rigidbody.cc:2265-2278`: `substep = timestep / substeps_per_frame` (default 10, `:1158`), loop substep + interpolasi kinematik + tulis pointcache `:2285-2289`.
- **Aetheria** `core/motion/src/core/sim/jolt_physics/step.rs:12-14`:
```rust
    /// Executes one deterministic fixed-timestep `Update(dt)` mirroring `JPH::PhysicsSystem::Update`.
    pub fn update(&mut self, dt: f32) -> &[JoltContactManifold] {
        let dt = dt.clamp(1e-4, 0.05);
```
- **Selisih:** satu `update(dt)` (`physics.rs:617`); dt>0,05 (mis. 12 fps = 0,083) dipotong diam-diam → slow-motion tanpa error; `evaluate_at` membaca pose terkini `jolt_world` sehingga scrub mundur pasca-step memberi pose salah kecuali sudah di-bake.
- **Dampak:** animasi — tunneling pada dt besar + tidak reproducible saat scrubbing.
- **Arah perbaikan (M):** loop substeps internal, clamp→bagi-otomatis atau `[CHECK]`, rigid ke PointCache.

#### MOT-04 | FModifier FnGenerator/Cycles/Generator tak kompatibel Blender | Sedang-Tinggi | `core/motion`
- **Blender** `makesdna/DNA_anim_enums.h:77-84`: `SIN/COS/TAN/SQRT/LN/SINC`; Cycles before/after independen incl. Mirror `:87-96`; Generator factorised `:63-66`; Stepped flags `:119-124`.
- **Aetheria** `interpolation.rs:899-905`: `Sine/Cosine/Square/Triangle/Sawtooth`.
- **Selisih:** hanya SIN/COS tumpang-tindih; TAN/SQRT/LN/SINC tak terwakili; Square/Triangle/Sawtooth tak berp Padanan; Cycles satu mode untuk kedua sisi; Stepped NO_BEFORE/NO_AFTER hilang. Klaim K-MOT4 "persis" hanya benar untuk urutan/stack.
- **Dampak:** animasi — kurva hasil impor Blender tak dapat direproduksi.
- **Arah perbaikan (S tambah TAN/SQRT/LN/SINC+factorised+per-sisi Cycles; M ekstensi Square dst. bertanda).**

#### MOT-05 | Handle satu `handle_type` per keyframe; Aligned parsial; HD_ALIGN_DOUBLESIDE hilang | Sedang | `core/motion`
- **Blender** `DNA_curve_enums.h:180-187` 6 tipe handle; `h1,h2` independen `DNA_curve_types.h:95-96` (kiri Free, kanan Auto bisa bersamaan).
- **Aetheria** `interpolation.rs:31-43`: satu enum per keyframe (5 tipe); Aligned hanya kolinearitas chord segmen (`:515-518`, diakui di kode).
- **Dampak:** animasi — handle campuran berubah bentuk saat round-trip (diakui `LAPORAN-...-ANIMATION.md:34-37`).
- **Arah perbaikan (M):** pisah left/right type (serde-default), Aligned sejati per-keyframe.

#### MOT-06 | Layered Action belum setara: tanpa Layer mixmode, slot string bukan handle bertipe | Sedang-Tinggi | `core/motion`
- **Blender** `makesdna/DNA_action_types.h:1217-1227`: `ActionLayer{name, influence, layer_flags, layer_mix_mode}` → Strip → Channelbag per `slot_handle`; slot punya `identifier`+`idtype`+handle stabil `:1249-1302`.
- **Aetheria** `timeline/action.rs:67-81`: `ActionClip{slots: BTreeMap<String,bag>}`, `""→"default"` heuristik; `AnimData.slot_id: String` (`anim_data.rs:28`).
- **Selisih:** satu strip multi-ID (Object+Material+Camera) dan blending antar-layer dalam satu action tak terwakili; workaround NLA tracks mengubah semantik.
- **Dampak:** animasi — action multi-ID fitur inti 5.x tak dapat diekspresikan.
- **Arah perbaikan (M slot bertipe+handle; L model Layer/Strip penuh atau dokumentasikan penggantian NLA secara eksplisit).**

#### MOT-07 | Mocap BVH / camera solve / retarget: kernel terisolasi, 0 pemanggil produksi | Sedang | `core/motion`
- **Bukti negatif [terukur]:** `rg -i -w "retarget|mocap"` di sparse Blender = 0 hit; pemanggil `parse_bvh|solve_camera_pnp|bundle_adjust|track_sequence|retarget_clip_from` di scene-core/studio-host/apps = 0 `[dibaca]` grep.
- **Aetheria** `timeline/mocap_import.rs:1-6` mengklaim jalur importer Blender di `io/fbx/io/usd-adjacent` — tidak terbukti dari sparse (BVH importer & `space_clip` di luar sparse → **tidak terverifikasi** untuk sisi Blender).
- **Selisih:** parser BVH, NCC/Harris, PnP+BA, retarget ada & teruji internal, tetapi pipeline mocap→action→scene tidak dapat dijalankan dari Studio/LLM.
- **Dampak:** animasi.
- **Arah perbaikan (M):** satu endpoint/tool per jalur, atau tandai "kernel saja" di laporan.

#### MOT-08 | Fluid: surface-nets (bukan marching cubes) + tanpa cache `.vdb` | Sedang | `core/motion`
- **Blender** `DNA_fluid_types.h:197-201`: mesh generator `IMPROVED/UNION`; domain GAS/LIQUID Mantaflow (solver di `extern/` **tidak terverifikasi (di luar sparse)**).
- **Aetheria** `sim/fluid_liquid.rs:14-22`: *"naive surface nets instead of marching cubes/tetrahedra … OpenVDB `.vdb` cache export deferred"* (diakui di header).
- **Selisih:** topologi meshing beda pada resolusi sama; tanpa cache persisten, render ulang sequence cairan = re-simulasi penuh.
- **Dampak:** animasi→render.
- **Arah perbaikan (L):** marching cubes/tetrahedra atas phi + ekspor cache grid.

### 5.5 Geometry + Conditioning

#### GEO-03 | IO utama hanya glb/obj/stl dengan cap keras; OBJ impor membuang UV/normal | Kritis | `core/geometry`
- **Blender** `io/ply/importer/ply_import.cc`, `io/fbx/importer/fbx_import_mesh.cc`, `io/usd/intern/usd_capi_import.cc` (importer lengkap di sparse) `[dibaca]`.
- **Aetheria** `core/geometry/src/core/io/import.rs:1-12`: *"Pure-Rust … importers (`.glb`, `.obj`, `.stl`)"*, `MAX_IMPORT_BYTES = 32 MiB`, `MAX_IMPORT_FACES = 200_000`; impor OBJ `:74-77` hanya mengambil indeks vertex pertama sebelum `/` — `vt/vn/mtl` dibuang; ekspor OBJ hanya `v`/`f` (`export/obj.rs:10-20`).
- **Selisih:** PLY/FBX/USD/Alembic-import **tidak ada** di dispatch; cap menolak aset produksi sah; round-trip OBJ ber-UV melalui jalur utama kehilangan UV (parser conditioning membaca `vt` tetapi tipe `Mesh` crate lain — jalur ganda). Ekspor `.blend` bergantung binary Blender eksternal (`export/blend.rs:1-13`).
- **Bukti:** `[dibaca]` kutipan di atas + census direktori `io/` Blender.
- **Dampak:** bikin aset — tahap pertama alur: scan (PLY), DCC (FBX/USD), OBJ ber-UV tidak masuk/keluar setia.
- **Arah perbaikan (M OBJ vt/vn + PLY; L FBX/USD).**

#### GEO-01 | Boolean: float + perturbasi operand; exact hanya fallback | Tinggi | `core/geometry`
- **Blender** `geometry/GEO_mesh_boolean.hh:23-33**: `enum Solver { MeshArr /*exact*/ = 0, Float = 1, Manifold = 2 }` — koordinat input tidak diubah jalur utama.
- **Aetheria** `core/csg/boolean/ops.rs:140-162`: 5 set perturbasi `~2e-6..2e-4` menggeser/menskala operand-B, hasil dikembalikan dari geometri tergeser; exact IMesh (`imesh.rs`) hanya sesudahnya `:174-178`; self-union gagal → `Err` `:99-103`.
- **Selisih:** sambungan coplanar (kasus paling umum merakit aset) berisiko dimensi akhir bergeser dari desain tanpa peringatan; Blender exact satu-operand justru untuk membersihkan self-intersection.
- **Bukti:** `[dibaca]` kutipan + `imesh.rs:1-30`; **[terukur]** probe Blender 5.3.1 headless: boolean difference coplanar EXACT → volume tepat 4,0, 0 tepi non-manifold (Lampiran A.2).
- **Dampak:** bikin aset — presisi rakitan diam-diam berubah.
- **Arah perbaikan (M):** exact/arrangement sebagai fallback pertama atau mode solver eksplisit; gate uji coplanar.

#### GEO-02 | Subsurf: clamp level 3 di stack, crease = ambang sudut global 55° | Tinggi | `core/geometry`
- **Blender** `makesdna/DNA_modifier_types.h:260-274`: `levels/renderLevels`, crease per-edge/per-vertex (0..1 semi-sharp), adaptive subdivision pixel/object-edge.
- **Aetheria** `modifiers/stack.rs:98-103`: `(*levels).clamp(1, 3)`, `crease_sharp.then_some(55.0)`; kernel `subsurf.rs:35-53` juga `levels.min(4)`.
- **Selisih:** level 4–6 tak tercapai dari stack; crease tak bisa digambar per-edge; tanpa adaptive & level render terpisah; limit surface hanya proyeksi cage.
- **Dampak:** bikin aset — alur standar low-poly→subsurf+crease→sculpt tak setia.
- **Arah perbaikan (M):** atribut crease edge `f32` di `PolyMesh` → bobot semi-sharp; naikkan clamp.

#### GEO-04 | Remesh/UV/repair terduplikasi geometry vs conditioning — langgar kontrak owner | Tinggi | `core/geometry` + `core/conditioning`
- **Blender** satu jalur kanonik: `blenkernel/intern/mesh_remesh_voxel.cc:186-202` OpenVDB `meshToLevelSet` + `volumeToMesh(adaptivity)`.
- **Aetheria:** `geometry/.../remesh/voxel.rs:11` Surface-Nets scanline **dan** `conditioning/src/voxel.rs:48` SDF+FloodFill+Freudenthal marching-tets; UV: LSCM/ABF+MaxRects (geometry) vs ARAP+skyline/exact (conditioning). Kontrak sendiri (`docs/ARCHITECTURE.md:27`, `docs/GEOMETRY.md` §4) menempatkan repair/remesh/UV hanya di conditioning — "Never duplicate … outside `core/conditioning`".
- **Selisih:** dua algoritma untuk nama fitur sama → hasil beda antar-pintu; fix harus dua kali; klaim paritas tak terlacak.
- **Dampak:** bikin aset + pemeliharaan.
- **Arah perbaikan (L):** satu remesher/UV kanonik per tipe mesh di conditioning; implementasi geometry jadi adapter tipis.

#### GEO-05 | Sculpt: Trim/Scrape/Smear/Simplify/Blob/Plane/Blur hilang; dyntopo menghapus UV | Tinggi | `core/geometry`
- **Blender** `DNA_brush_enums.h`: `SCRAPE=10, SIMPLIFY=15, BLOB=17, SMEAR=29, PLANE=33, BLUR=34` + Trim (`editors/sculpt_paint/mesh/sculpt_trim.cc`).
- **Aetheria** `core/shaping/deform/sculpt.rs:7-42` 34 varian tanpa padanan langsung keenamnya; `dyntopo.rs:112-122`:
```rust
        let mut nf = template.clone();
        nf.verts = smallvec::smallvec![a, b, c];
        nf.uvs.clear();
        nf.colors.clear();
```
- **Selisih:** split dyntopo mengosongkan UV+warna → sculpt di mesh ber-UV merusak tekstur (Blender menginterpolasi custom-data PBVH). Cloth brush eksplisit tanpa gravitasi/tabrak (`sculpt.rs:776-778`).
- **Dampak:** bikin aset — sculpt organik kehilangan alat harian.
- **Arah perbaikan (S interpolasi barycentric saat split; M mode Trim/Scrape/Smear).**

#### GEO-06 | Decimate hanya Collapse-QEM; ±16 tipe modifier Blender tanpa padanan stack | Sedang | `core/geometry`
- **Blender** `MOD_decimate.cc:173-192`: `COLLAPSE/UNSUBDIV/DISSOLVE` (+symmetry, delimit).
- **Aetheria** `core/model/ops/decimate.rs:5-23`: hanya QEM-collapse, `ratio.clamp(0.05, 1.0)`.
- **Selisih:** Dissolve/Unsubdivide (alat harian retopo game-ready) hilang; dari ±62 modifier mesh non-GP Blender, stack Aetheria (42) tak punya padanan untuk cloth/fluid/ocean/softbody/particle/collision/dynamicpaint/lineart/meshdeform/mesh_to_volume/volume_to_mesh/volume_displace/weightvgedit/weightvgmix/weld-sebagai-modifier/armature — sebagian adalah *sistem* di motion/rigging, tetapi bukan modifier stack yang dapat dirantai dalam satu evaluasi `[dibaca]` census.
- **Dampak:** bikin aset.
- **Arah perbaikan (M):** mode Dissolve/Unsubdivide di file sama; varian stack tipis → delegasi motion.

#### GEO-07 | Modifier Build & Skin salah semantik total | Sedang | `core/geometry`
- **Blender** `MOD_build.cc:80-94`: `frac = (ctime - start)/length` → jumlah face/edge terungkap proporsional (+reverse/randomize).
- **Aetheria** `modifiers/stack.rs:356-366`:
```rust
                ModifierKind::Build { factor } => {
                    let mut out = cur.clone();
                    if !out.verts.is_empty() {
                        let centroid = out.verts.iter().fold(Vec3::ZERO, |acc, v| acc + *v)
                            * (1.0 / out.verts.len() as f64);
                        for v in out.verts.iter_mut() {
                            *v = centroid + (*v - centroid) * *factor;
```
- **Selisih:** "Build" Aetheria hanya menskalakan mesh dari centroid — reveal-animation mustahil. Skin Aetheria mengambil semua edge mesh sebagai skeleton radius seragam (`topology_apply.rs:1762-1775`) vs Blender layer skin root/branch+radius per-vertex.
- **Dampak:** bikin aset — hasil bentuk lain tanpa error.
- **Arah perbaikan (S Build face-proportion+waktu; M Skin per-vertex).**

#### GEO-08 | Tak ada NURBS surface patch; teks = kotak bitmap 5×7 | Sedang | `core/geometry`
- **Blender** `DNA_curve_types.h:151-163`: `Nurb{type, pntsu/pntsv, resolu/resolv, orderu/orderv, knots}` — surface U×V, bevel/taper object, fill; teks dari outline VFont (`vfont_curve.cc`).
- **Aetheria** `core/model/text_object.rs:1-7`: font bitmap 5×7 bawaan, tiap piksel = box `make_box(unit*0.92)` terpisah, lowercase→uppercase; NURBS hanya kurva 1D (`curves.rs:39-48`), grep patch = nihil `[dibaca]`.
- **Selisih:** permukaan NURBS presisi (karoseri/hull) dan teks produksi tak dapat dibuat setia.
- **Dampak:** bikin aset.
- **Arah perbaikan (M patch tensor-product U×V dari Cox-de Boor yang ada; L teks TTF outline, S minimal gabung piksel).**

#### GEO-09 | Primitif "icosphere" dipetakan ke UV sphere | Rendah | `core/geometry`
- **Aetheria** `create.rs:94`: `"ico_sphere" | "icosphere" => Ok(make_sphere(size * 0.5, 12, 8, op_id))` vs Blender `bmo_create_icosphere_def` subdivisi rekursif (`bmesh_opdefines.cc:2391`) `[dibaca]`. Topologi beda (pole UV vs triangulasi seragam) tanpa penanda.
- **Bukti:** `[terukur]` probe Blender: icosphere subdiv 1/2/3 = 12/42/162 vert (Lampiran A.2) — topologi tri-seragam, tidak dapat direproduksi UV sphere 12×8.
- **Arah perbaikan (S):** implementasikan icosphere sejati atau beri error eksplisit.

### 5.6 Audio

#### AUD-01 | Ducking + loudnorm FFmpeg yang dijanjikan skema tool tidak ada di mux | Tinggi | `core/scene-core` + `core/llm-runtime`
- **Aetheria** `core/llm-runtime/src/tool/film_audio/definition.rs:67-74` menjanjikan `"duck": sidechaincompress…` dan `"loudnorm": EBU R128 (I=-16)…`, tetapi mux nyata `core/scene-core/src/video_export.rs:559-573` hanya:
```rust
let mix = format!("{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[aout]", ...);
cmd.args(["-c:a", audio_codec, "-b:a", "192k", "-shortest"]);
```
- **Selisih:** nol `sidechaincompress/loudnorm/limiter/-ar` di filtergraph `[terukur]` grep `loudnorm` repo = 8 hit, 0 di scene-core; flag `duck/loudnorm` hanya ditulis JSON `audio_mix` (`film_audio/execute.rs:577-591`) yang tak pernah dibaca `video_export`. Ducking nyata hanya di `storyboard_mixer.py:257-264` — jalur yang tidak dipakai `film_audio`.
- **Bukti:** `[dibaca]` ketiga file; `[terukur]` grep.
- **Dampak:** SFX/audio — BGM menimpa voice level penuh; loudness akhir tak terkendali.
- **Arah perbaikan (M):** satu filtergraph kanonis di `video_export` (sidechain/volume-envelope + loudnorm terukur); hapus klaim skema tak terpenuhi.

#### AUD-02 | "-14 LUFS mastering" tidak ada pengukuran loudness; target −14 vs −16 vs bebas | Tinggi | `core/audio` + `core/scene-core`
- Klaim: `voicebox_engine.py:12`, `voicebox.rs:42`, `docs/ARCHITECTURE.md:33`, `RUNTIME-AUTHORITY.md:31` ("-14 LUFS") vs `definition.rs:73` (I=-16) vs `apps/src/types/filmProject.ts:265` (`loudnormLufs` tanpa konsumen).
- Implementasi nyata `voicebox_engine.py:578-588`: rantai Pedalboard berakhir `Limiter(threshold_db=-1.0)` — limiter sample-peak, tanpa K-weighting/gated loudness/true-peak. Satu-satunya "LUFS" terhitung = aproksimasi `20·log10(RMS)` "K-weighting deferred" (`sequencer/audio_mix.rs:380-399`) dan fungsinya **tak terpakai**. `storyboard_mixer.py:285` menerapkan konstanta "−1.0 dBTP" ke sample peak (bukan oversampled true-peak) `[dibaca]`.
- **Bukti:** `[terukur]` grep `LUFS|loudnorm|K-weighted` di `core/audio` = 113 hit, semuanya klaim/komentar/peak.
- **Dampak:** SFX/audio — loudness antar-video inkonsisten; normalisasi platform mengubah level tak terduga.
- **Arah perbaikan (M):** pilih satu target; ukur gated LUFS + true-peak (loudnorm terukur atau BS.1770 Rust); perbaiki semua klaim.

#### AUD-03 | Tiga mesin mixdown paralel; Rust sequencer & Python mixing/preview yatim terhadap export | Tinggi | `core/scene-core` + `core/audio`
- `sequencer/audio_mix.rs` (mixdown stereo, pitch-keys, 3D gain, loudness) hanya dipanggil test-nya sendiri (`:520-617`) `[dibaca]`; `video_export.rs` dan `assembly.rs:198-223` menduplikasi filtergraph ffmpeg yang sama (INT-03). Python `mixing_engine.py` + `preview_engine.py` hanya diimpor test-nya; yang hidup hanya `storyboard_mixer.py` + mux ffmpeg per-track.
- **Selisih vs Blender:** satu jalur Audaspace `BKE_sound_mixdown` (`sound.cc:806-829`, pitch per-frame `:1072`, time-stretch `:1630`, doppler `:848`) vs 3+ jalur offline Aetheria yang hasilnya bisa berbeda untuk konten sama.
- **Dampak:** SFX/audio — pitch/spatial/AV-sync Rust tidak pernah mencapai MP4.
- **Arah perbaikan (L):** tetapkan satu owner mixdown; hapus duplikasi; tandai yatim sebagai internal-test/deprecated.

#### AUD-04 | TTS batch offline, dependensi Python tak terpin, VoxCPM remote HF | Sedang-Tinggi | `core/audio` + `core/llm-runtime`
- Kokoro: `create(text, voice, lang="en-us")` (`voicebox_engine.py:991-993`), sample rate tidak dipin kode; model 325 MB ada di tree `[terukur]` listing. VoxCPM2 remote via Gradio `openbmb/VoxCPM-Demo`, timeout 180 s (`:996-997`). "Streaming" Edge = tulis MP3 lalu baca utuh (`:949-966`); `/speak` sinkron blocking (`:2175-2187`).
- `requirements-ci.txt:1-4` hanya pin numpy+opencv; impor `soundfile/kokoro_onnx/edge_tts/uvicorn/gradio_client` tak terpin di mana pun `[terukur]`; binary dipanggil hardcoded `"python"` (`voicebox.rs:261`); jalur Kokoro tanpa fallback → ImportError = gagal total.
- **Dampak:** SFX/audio — reproduksibilitas setup buruk, gagal senyap tergantung venv mesin.
- **Arah perbaikan (S–M):** `requirements.txt` terpin + health-check saat startup (sudah ada `/health:2146-2152`, pakai di startup) + resolusi python dari config.

#### AUD-05 | Lip-sync: inti RMS nyata, fallback `.words.json` fabrikasi, dua aligner, riser tak ter-seed | Sedang | `core/audio` + `core/scene-core`
- **Aetheria** `core/scene-core/src/video_export.rs:890-892`:
```rust
out.push((start + ws.max(0.0), 0.25));
out.push((start + mid.max(0.0), 0.82));
out.push((start + we.max(ws), 0.05));
```
- **Selisih:** jalur `.words.json` mengarang envelope konstan (mulut membuka 0,82 saat jeda); dua aligner RMS dengan ambang beda (`voicebox_engine.py:1562` thresh 0,004/5% vs `sfx_engine.py:783` 0,015/14%); `generate_noise_sweep` memakai `random.random()` global tak ter-seed (`sfx_engine.py:31-44`) sementara generator lain memakai `Random(seed)`.
- **Bukti:** `[dibaca]` kutipan + kedua aligner. Inti RMS per-frame dari WAV asli (`sfx_engine.py:757-774`) dan sinkron durasi scene dari WAV (`execute.rs:421`) terverifikasi nyata.
- **Dampak:** animasi/SFX — lip-sync salah saat metadata kata yang dipakai; riser tak reprodusibel.
- **Arah perbaikan (S):** seed-kan sweep, satu aligner kanonis, tandai fallback sebagai estimasi.

## 6. Temuan internal (Bagian B)

#### INT-01 | File raksasa monolitik melanggar norma "one feature per file" | Sedang | `core/scene-core` dkk.
`[terukur]` hitung baris 970 berkas `.rs` (perintah di Lampiran A): `compositor/dag.rs` **8.507 baris**, `grease_pencil/mod.rs` 6.052 (96 `pub fn`), `compositor/algos.rs` 4.326, `rigging/.../skinning.rs` 3.673, `sequencer/strips.rs` 3.425, `geometry/.../sculpt.rs` 2.784, `material/.../ir.rs` 2.739, `material/.../evaluator.rs` 2.588, `motion/.../interpolation.rs` 2.536. Satu fungsi `evaluate_ctx` membentang `dag.rs:2121→4588` (±2.467 baris). Bertentangan dengan `AGENTS.md` §3 (satu fitur per berkas `snake_case.rs`). Dampak: review/audit per-fitur sulit; perubahan lokal berisiko regresi silang. Arah: pecah `dag.rs` per concern-group node (M–L).

#### INT-02 | Modul publik `lipsync_bake` mati total di luar test-nya | Sedang | `core/scene-core`
`[terukur]` hitung kata `lipsync_bake`: hanya deklarasi `pub mod` (`lib.rs:26`) + berkasnya sendiri. `viseme_track_from_words_json` (`lipsync_bake.rs:150`), `BakeLock`, `blink_times` 0 pemanggil produksi; jalur yang jalan adalah `lipsync_rms_track` di `video_export.rs:424-429`. Laporan WORKFLOW tetap mengklaim K-WF10 selesai. Arah (S): tandai deprecated atau hubungkan.

#### INT-03 | Duplikasi filtergraph mux ffmpeg di dua berkas | Sedang | `core/scene-core`
`video_export.rs:541-576` dan `assembly.rs:198-223` mengimplementasikan konstruksi `adelay/volume/amix…normalize=0` + pemilihan codec secara terpisah `[dibaca]`. Perbaikan AUD-01 harus dua kali atau akan divergen. Arah (S): satu helper filtergraph dipakai keduanya.

#### INT-04 | Submodul conditioning & geometry `print` tanpa pemakai eksternal | Rendah-Sedang | `core/conditioning`, `core/geometry`
`[terukur]` untuk tiap `pub mod`, hitung `nama::` di luar crate pemilik: conditioning — ZERO eksternal: `ao_policy, form, hull, hull_policy, local, parallel, qem_policy, subdiv` (jembatan produksi `hullyeah_bridge.rs:15-25` hanya memakai 8 modul lain); `geometry::print` (`lib.rs:13`) ZERO eksternal — jalur DFM produksi memakai `core::check_sliceability` (`forma_bridge.rs:459,482`). Catatan: "publik tak terpakai" ≠ mati (mis. `ffmpeg_util` dipakai internal) — yang keras tetap INT-02/AUD-03. Arah (S): turunkan visibilitas ke `pub(crate)` atau tandai internal-only.

#### INT-05 | Enam implementasi BVH tumpang-tindih | Sedang | lintas crate
`[terukur]` berkas `*bvh*.rs`: `geometry/.../queries/bvh.rs` 991 baris (SAH 12-bin f64, `MeshBvh:68`), `geometry/src/print/bvh.rs` 672 (`TriBvh:47`), `geometry/.../csg/boolean/bvh.rs` 408, `conditioning/src/bvh/core.rs` 840, `render-cpu/src/bvh/bvh4.rs` 1.061 (`SceneBvh:227`), `rigging/src/lint/bvh.rs` 359. Sebagian beralasan (f32 renderer vs f64 kernel), tetapi `print/bvh.rs` vs `queries/bvh.rs` sama-sama BVH segitiga f64 atas `PolyMesh` di crate sama tanpa API bersama. Duplikasi serupa: `waveform_peaks` di Python dan Rust; noise value/perlin di 4 crate. Arah (M): konsolidasi BVH f64 geometry; pertahankan BVH4 renderer.

#### INT-06 | Test vakum sangat sedikit (2), bukan epidemi | Rendah | lintas crate
`[terukur]` parser brace-matching atas 1.782 `#[test]`: 35 tanpa `assert!` tekstual, setelah helper diperiksa hanya 2 vakum: `core/llm-runtime/src/bridge/kiro.rs:575-579` (hanya `let _ = …`) dan `render-cpu/.../bsdf.rs:1072-1111` (`debug_furnace_cases` hanya `eprintln!`). Grep `assert!(true)` repo-wide = 0 `[terukur]`. Kualitas test pada umumnya baik (helper ber-assert); dua test "smoke" ini takkan pernah gagal kecuali panic. Arah (S): beri assert atau tandai `#[ignore]` dengan alasan.

#### INT-07 | Nondeterminisme: Rust bersih; risiko di Python & chunking paralel hardware-dependent | Rendah-Sedang | `core/audio`, `core/conditioning`
`[terukur]` pemindaian `core/**/*.rs`: `thread_rng`=0, seed-dari-waktu=0, `par_iter()`=0 (paralelisme via `std::thread::scope`); 651 baris menyebut `HashMap` tetapi jalur output sampel memakai `BTreeMap`+sort. Risiko nyata: (a) `random.random()` tak ter-seed di `sfx_engine.py:44` (AUD-05); (b) `conditioning/src/parallel.rs:115-145` — jumlah worker `available_parallelism().clamp(1,16)` menentukan partisi chunk float → hasil tidak bit-identik lintas mesin untuk pemanggil seperti `voxel.rs:164`. Arah (S): seed tetap di jalur audio; partisi deterministik di conditioning.

#### INT-08 | Dokumentasi ≠ kode (3 contoh konkret) | Sedang | root docs
1. **"SELESAI" vs deviasi tercatat sendiri:** `LAPORAN-STATUS-PARITAS.md:21-22` menyatakan K-CMP1–20 & K-WF1–20 SELESAI; dokumen compositing sendiri (`LAPORAN-STATUS-PARITAS-COMPOSITING.md:68`) mengakui tanpa playback `cpal` (grep `cpal` di `Cargo.toml` = 0 `[terukur]`), tanpa K-weighting. Indeks yang sama (`:35-36`) mengakui `npm run test:fast` "belum dijalankan sejak sebelum rangkaian kernel ini" — bertentangan dengan pola "satu commit terverifikasi" di dokumen yang sama.
2. **Klaim loudness** −14 LUFS di `ARCHITECTURE.md:33`, `RUNTIME-AUTHORITY.md:31`, prompt default vs implementasi tanpa pengukuran (AUD-02).
3. **Instruksi build basi:** header `core/geometry/wasm/src/lib.rs:1-3` memerintahkan `cargo build --release … --manifest-path crates/sculta-wasm/Cargo.toml` — path tidak ada (crate nyata `core/geometry/wasm`, nama `geometry-wasm`), dan `--release` dilarang `AGENTS.md` §2. Seluruh header laporan paritas masih mem-pin Blender `065ab41f…` (`LAPORAN-STATUS-PARITAS.md:3`), bukan acuan audit ini `6dba84d9…` v5.3.1. Plus: indeks menunjuk 3 file GEOMETRY yang **tidak ada** (GEO-04) `[dibaca]`.
Arah (S): perbarui pin persepsi + klaim loudness; hapus rujukan file hilang atau pulihkan filenya.

## 7. Peta prioritas per tahap alur fokus

Matriks dampak (● besar, ◐ sedang, ○ kecil) × usaha. Urutan pengerjaan yang disarankan per tahap mengikuti baris teratas.

| ID | Temuan | Aset | Animasi | SFX/Audio | Render | Usaha |
|---|---|---|---|---|---|---|
| GEO-03 | IO glb/obj/stl saja, cap 32 MiB/200k, OBJ buang UV | ● | ○ | ○ | ◐ | M (OBJ+PLY) / L (FBX,USD) |
| GEO-01 | Boolean float+perturbasi, exact fallback | ● | ○ | ○ | ◐ | M |
| GEO-02 | Subsurf clamp 3, crease global 55° | ● | ○ | ○ | ◐ | M |
| GEO-04 | Remesh/UV ganda geometry↔conditioning | ● | ○ | ○ | ○ | L |
| GEO-05 | Dyntopo hapus UV; brush Trim/Scrape/… hilang | ● | ○ | ○ | ○ | S+M |
| GEO-07 | Build/Skin salah semantik | ● | ◐ | ○ | ○ | S/M |
| GEO-06 | Decimate 1 mode; ±16 modifier tanpa stack | ● | ○ | ○ | ○ | M |
| GEO-08 | Tanpa NURBS patch; teks bitmap | ● | ○ | ○ | ◐ | M/L |
| RIG-05 | Bone Heat/BBW turun kelas >1500 vert | ◐ | ● | ○ | ○ | M–L |
| RIG-01 | Roll tak dilipat ke FK | ○ | ● | ○ | ◐ | L |
| RIG-02 | Produksi selalu DQS kaku; stack/B-Bone/envelope yatim | ○ | ● | ○ | ● | S–M |
| RIG-06 | Shape-key timeline/mask/ekstrapolasi tak terhubung | ○ | ● | ○ | ◐ | S |
| RIG-04 | Drivers tanpa ekspresi; target shape-key dibuang; 2 sistem | ○ | ● | ○ | ◐ | M/L |
| RIG-03 | Urutan constraint stack dibuang | ○ | ● | ○ | ○ | M |
| RIG-07 | iTaSC pole diabaikan; stiffness Euler | ○ | ● | ○ | ○ | M/L |
| RIG-08 | PoseLibrary yatim; weight-paint produksi inline duplikat | ○ | ● | ○ | ○ | S/M |
| MOT-02 | `evaluate_at` tak konsumsi particle/soft/hair/volume | ○ | ● | ○ | ● | M |
| MOT-03 | Rigid tanpa substep; dt clamp senyap | ○ | ● | ○ | ◐ | M |
| MOT-01 | NLA HoldForward salah di kedua ujung | ○ | ● | ○ | ○ | S |
| MOT-06 | Layered Action tak setara (slot string) | ○ | ● | ○ | ○ | M–L |
| MOT-04 | FModifier kosakata fungsi tak kompatibel | ○ | ● | ○ | ○ | S–M |
| MOT-05 | Handle tunggal per keyframe | ○ | ● | ○ | ○ | M |
| MOT-07 | BVH/camera-solve/retarget 0 pemanggil | ○ | ● | ○ | ◐ | M |
| MOT-08 | Fluid surface-nets, tanpa cache `.vdb` | ○ | ● | ○ | ◐ | L |
| AUD-01 | Ducking+loudnorm diklaim, mux hanya `amix` | ○ | ○ | ● | ◐ | M |
| AUD-02 | −14 LUFS tanpa pengukuran; target ganda | ○ | ○ | ● | ◐ | M |
| AUD-03 | 3 mesin mixdown; Rust yatim | ○ | ○ | ● | ◐ | L |
| AUD-04 | TTS dependensi tak terpin, VoxCPM remote | ○ | ○ | ● | ○ | S–M |
| AUD-05 | Fallback lip-sync fabrikasi; riser tak ter-seed | ○ | ◐ | ● | ○ | S |
| MAT-01 | Principled 34→7 socket, input terhubung dibuang | ◐ | ○ | ○ | ● | L (S utk `[CHECK]`) |
| MAT-02 | WGSL graf tak ter-wire ke produksi | ◐ | ○ | ○ | ● | L |
| MAT-05/REN-08 | Color management 3 jalur divergen (akar sama) | ○ | ○ | ○ | ● | M (kerjakan sekali) |
| REN-07 | Pass registry 56, populasi 19 ch EXR/5 buf GPU | ○ | ○ | ○ | ● | M |
| REN-03 | Mesh emissive bukan sumber NEE | ○ | ○ | ○ | ● | M |
| REN-01 | MNEE absent (photon map saja) | ○ | ○ | ○ | ● | L |
| REN-04 | Denoise tiruan OIDN, aux specular kosong | ○ | ○ | ○ | ● | S/M |
| REN-05 | EEVEE RT tanpa Hi-Z/temporal denoise | ○ | ○ | ○ | ● | L |
| REN-06 | GPU: 8 lampu, 5 shadow, CSM 1024², point 1 wajah | ○ | ○ | ○ | ● | M |
| REN-02 | Guiding yatim | ○ | ○ | ○ | ◐ | M |
| MAT-03 | Brick/Checker/Wave/Gabor hilang/hardcoded | ● | ○ | ○ | ◐ | M |
| MAT-04 | Bake pass filter Cycles absent | ● | ○ | ○ | ◐ | L |
| MAT-06 | ImageTexture tanpa alpha/UDIM/path/mipmap | ● | ○ | ○ | ◐ | S/M |
| MAT-07 | Node konteks aproksimasi senyap | ○ | ○ | ○ | ◐ | S–M |
| MAT-08 | ±15 node hilang; `OutputSlots` tanpa normal | ● | ○ | ○ | ◐ | S/M |
| INT-01 | File raksasa (dag.rs 8.507 baris, fn ±2.467) | ◐ | ◐ | ◐ | ◐ | M–L |
| INT-02/03/04/05 | Modul mati, filtergraph ganda, BVH×6 | ◐ | ◐ | ◐ | ◐ | S–M |

**Urutan tercepat menutup gap per tahap:** Aset — GEO-03 (OBJ vt/vn + cap opsi) → GEO-05a (UV dyntopo, S) → GEO-02 crease; Animasi — MOT-01 (S) → RIG-06 (S) → RIG-02 dispatch (S–M) → MOT-02 (M); SFX — AUD-05 seed (S) → AUD-01/02 (M, satu filtergraph); Render — MAT-05/REN-08 satu color-management (M) → REN-07 populasi pass (M) → REN-03 triangle lights (M).

## 8. Estimasi besar GAP per temuan — kenapa, dan harusnya bagaimana

Bagian ini menjawab tiga hal per temuan: **harusnya bagaimana menurut Blender** (source @ `6dba84d9` v5.3.1 atau probe headless `[terukur]`), **sekarang bagaimana di Aetheria** (kode), dan **perkiraan besar selisihnya**. Bukti hanya dari source Blender + probe + kode Aetheria — bukan dari dokumen laporan lain. Label: `[terukur]` = angka probe/eksekusi/hitungan eksplisit dari konstanta kode; `[dibaca]` = dibaca di source; `[perkiraan]` = ekstrapolasi yang ditandai.

### 8.1 Geometry + Conditioning

| ID | Harusnya (Blender) | Sekarang (Aetheria) | Perkiraan besar GAP | Kenapa |
|---|---|---|---|---|
| GEO-01 | Boolean-difference coplanar dengan solver EXACT: volume **tepat 4,0**, 0 tepi non-manifold `[terukur probe A.2]`; solver utama MeshArr/Manifold, koordinat tak diubah `GEO_mesh_boolean.hh:23` `[dibaca]` | Float BVH dulu, lalu operand-B digeser/diskala dengan perturbasi (norma terbesar 2,52e-4 dari konstanta `[terukur]` di `ops.rs:140-148`), exact hanya fallback | Volume meleset `[perkiraan]` **0,01–0,04%** (skala 1+1,3e-4 → volume ~3,9e-4 relatif; geser 2,5e-4 × luas muka) + risiko gagal total (`Err`) pada self-union | Strategi float-first di `boolean_op` (`ops.rs:120-181`): perturbasi dipilih untuk memecah koplanar, bukan arrangement eksak sebagai jalur utama |
| GEO-02 | Subsurf: L1=26, L2=98, **L3=386 vert** `[terukur probe]`; level & renderLevels terpisah s.d. 6, crease atribut per-edge 0..1, adaptive `DNA_modifier_types.h:260-274` `[dibaca]` | Stack clamp level **1–3** (`stack.rs:100`), kernel `min(4)`; crease = ambang dihedral global 55° | Langit-langit level hilang 3 level: L6 Blender `[perkiraan ekstrapolasi ×4/level dari 386]` ≈ **24.704 vert** tak tercapai; crease kontinu 0..1 menjadi **1 bit** (tajam/tidak) | Clamp pengaman di stack + crease disederhanakan jadi sudut, bukan atribut edge di `PolyMesh` |
| GEO-03 | Importer PLY/FBX/USD/Alembic/OBJ/STL lengkap di sparse (`io/ply/importer/ply_import.cc` dst.) `[dibaca]`; OBJ membawa vt/vn | Dispatch hanya `.glb/.obj/.stl`; cap keras `32 MiB / 200_000 faces` (`import.rs:11-12`); OBJ impor membuang `vt/vn` (`import.rs:74-77`) | Format impor **3 vs ±8**; file >200k faces / >32 MiB ditolak **100%** (biner); UV+normal OBJ hilang **100%** di jalur utama | Importer ditulis minimal pure-Rust + cap pengaman; vt/vn tak pernah diparse di jalur geometry |
| GEO-04 | Satu jalur voxel-remesh kanonik OpenVDB `mesh_remesh_voxel.cc:186-202` `[dibaca]` | **Dua** voxel remesher (geometry Surface-Nets vs conditioning SDF/Freudenthal) + **dua** jalur UV unwrap/pack | Implementasi ganda **2×** untuk nama fitur yang sama; hasil antar-jalur bisa beda topologi | Kontrak owner dilanggar: algoritma sama ditulis di dua crate dengan semantik berbeda |
| GEO-05 | Seri brush 1–35 `DNA_brush_enums.h`; dyntopo menginterpolasi custom-data (UV/warna) antar-split | 34 varian tanpa Trim/Scrape polos/Simplify/Blob/Smear umum/Plane/Blur; split dyntopo `nf.uvs.clear(); nf.colors.clear()` (`dyntopo.rs:112-122`) | 6 tipe brush hilang dari 35 (**≈17%** seri); retensi UV saat split **0%** vs seharusnya 100% (barycentric) | Mode baru tak pernah ditambah; jalur split menyalin template lalu mengosongkan atribut |
| GEO-06 | Decimate 3 mode: Collapse/Unsubdivide/Dissolve `MOD_decimate.cc:173-192`; ±62 modifier mesh di `modifiers/intern` | Decimate hanya Collapse-QEM ratio ≥0,05 (`decimate.rs:23`); stack 42 varian | Mode decimate **1/3**; reduksi maksimum 95% (lantai 0,05) vs Dissolve planar; ±16 tipe modifier tanpa padanan stack | Hanya satu mode diimplementasikan; tipe sim/volume tak dijadikan varian stack |
| GEO-07 | Build: fraksi face/edge terungkap = `(ctime-start)/length` `MOD_build.cc:80-94` | "Build" = skala semua vertex dari centroid ×factor (`stack.rs:356-366`) | Pada factor 0,5: Blender menampilkan **50% face**, Aetheria **100% face** pada ukuran 50% — selisih cakupan tampil **50 poin persentase**, semantik salah total | Varian Build diimplementasikan sebagai transform, bukan pemotongan proporsional |
| GEO-08 | Curve = data `Nurb{pntsu/pntsv, resolu/resolv, orderu/orderv, knots}` surface U×V `DNA_curve_types.h:151-163`; teks outline VFont | Tak ada evaluator patch NURBS (grep nihil); teks = box per piksel skala 0,92 (`text_object.rs:131-137`) | Patch surface: **0** fungsi vs tensor-product U×V; huruf teks bercelah **≈8%** antar-piksel + hanya ASCII atas 5×7 | Substrat curve Aetheria evaluator stateless 1D, bukan datablock curve; teks memakai bitmap bawaan |
| GEO-09 | Icosphere subdiv 1/2/3 = **12/42/162 vert** tri-seragam `[terukur probe]` | `"icosphere"` → UV sphere `make_sphere(…,12,8)` (`create.rs:94`) | Topologi salah **100%** untuk setiap panggilan icosphere (pole UV vs triangulasi seragam) | Mapping primitif menyatukan nama ico ke generator sphere yang ada |

### 8.2 Rigging

| ID | Harusnya (Blender) | Sekarang (Aetheria) | Perkiraan besar GAP | Kenapa |
|---|---|---|---|---|
| RIG-01 | Roll dilipat ke rest matrix `arm_mat` dari `vec_roll_to_mat3` di setiap FK (`armature.cc:2266-2273`) | `evaluate_world_poses` tak memakai roll untuk FK utama (`skeleton.rs:312-316,1640-1651`) | Twist kulit meleset **sebesar sudut roll itu sendiri** (0–360°) mengelilingi sumbu tulang | FK dibangun dari `world_rot*local_r`, frame rest (head/tail/roll) tidak pernah dikomposisi |
| RIG-02 | Modifier Armature: mode DQS/LBS/envelope/B-Bone/stack dipilih per-modifier (`armature_deform.cc:127-210`) | Produksi selalu `true` → DQS kaku dari `world_rot` saja (`evaluation.rs:1087`, `skinning.rs:1036`); scaled/stack/B-Bone/envelope 0 caller | Mode terjangkau produksi **1 dari ±6**; skala non-uniform bone hilang **100%** (DQ dari rotasi saja) | `build_skinned_mesh_data_with_poses(...,true)` hardcode; jalur mode lain tak didispatch |
| RIG-03 | Stack dievaluasi sekuensial apa adanya; `ownspace/tarspace/enforce` per-constraint (`DNA_constraint_types.h:681-695`) | Entry direkonstruksi: `enabled=true, influence=1, spaces=World, constinv=None` (`rig_scene.rs:130-141`) | Influence otor author 0,5 menjadi 1,0 = **2× lebih kuat**; urutan interleaved hilang seluruhnya | `RigSystem::evaluate` memfilter per-jenis lalu membangun ulang entry default |
| RIG-04 | Driver mengevaluasi **ekspresi** atas variabel (`fcurve_driver.cc:1149-1156` `BLI_expr_pylike_eval`) | `DriverInstance` tanpa field ekspresi; hasil ke shape-key ditulis ke `banks_clone` yang dibuang (`rig_scene.rs:152-161`) | Dukungan ekspresi **0**; efek driver→shapekey di `RigSystem::evaluate` hilang **100%** | Tak ada evaluator ekspresi; clone hasil driver tak pernah ditulis balik |
| RIG-05 | Bone Heat: solver sparse Eigen `meshlaplacian.cc:335-342` segala ukuran + sumber B-Bone multi-segment | `if n > 1500` → heuristik inverse-quartic (`skinning.rs:319-326`); BBW dense `LᵀL` lalu fallback sama | Mesh >1.500 vert = **100% mesh produksi praktis** kehilangan fidelitas heat; ambang persis 1.500 | Matriks dense tak scalable → diganti heuristik di atas ambang |
| RIG-06 | Shape key: `curval` × per-vertex weight dari vgroup (`key.cc:916-920`); slider bisa negatif | Produksi: filter `clamp(0,1)>eps` + `apply_in_place` mask `None` (`evaluation.rs:980-991`) | Setengah rentang slider negatif **mati** (slider −1..1 → 50% rentang); pengaruh mask vgroup **0%** | `apply_in_place(None)` dipilih di jalur produksi; filter clamp membuang bobot negatif |
| RIG-07 | IK: pole target+angle, orient weight dari target (`DNA_constraint_types.h:758-766`) | Dispatch iTaSC tanpa pole; task orientasi ke rotasi pra-solve (`constraints.rs:937-949`) | Pole diteruskan **0**; orientasi tip meleset sebesar perubahan pose selama solve | Argumen pole tak diteruskan ke solver; target orientasi diambil dari pose lama |
| RIG-08 | Pose library = asset Action, blend −1..1 (negatif = subtract) `pose_lib_2.cc:679-688` | `blend.clamp(0,1)`; di luar `RigSystem`; 0 caller (`pose_library.rs:61-68`) | Setengah rentang blend (−1..0) hilang; pemakaian produksi **0** | Library dibuat sbg snapshot lepas substrat, bukan field RigSystem |

### 8.3 Motion

| ID | Harusnya (Blender) | Sekarang (Aetheria) | Perkiraan besar GAP | Kenapa |
|---|---|---|---|---|
| MOT-01 | Sesudah strip: HOLD & HOLD_FORWARD sama-sama **di-clamp ke frame terakhir** (`anim_sys.cc:845-872`); sebelum strip pertama hanya HOLD yang hold | `HoldForward => {}` membiarkan `played % cycle` berjalan (`overlay.rs:669-676`); sebelum strip pertama disamakan Hold | Error waktu **tak terbatas**: di `end+100` frame, pose berputar penuh berulang vs seharusnya diam di frame terakhir; sebelum mulai muncul lebih awal sebesar jendela strip | Cabang extend tidak di-clamp untuk HoldForward |
| MOT-02 | Depsgraph mengevaluasi sim+cache tiap frame (`rigidbody.cc:2285-2289`) | `evaluate_at`: hanya cloth-cache yang disampling dari pointcache system; particle/softbody/hair/volume **0 sampling**; stepping produksi hanya jolt+cloth bersyarat (`video_export.rs:624-632`) | Subsistem ter-render otomatis **1 dari 5** (cloth); 4 subsistem lain 0% tampil tanpa step manual | `evaluate_at` tak pernah membaca state sim selain cloth/rigid-delta |
| MOT-03 | Frame dibagi **10 substep** + interpolasi kinematik + pointcache (`rigidbody.cc:1158,2265-2278`) | Satu `update(dt)`, `dt.clamp(1e-4, 0.05)` (`step.rs:13`) | Di 12 fps dt=0,0833 → terpotong ke 0,05: animasi berjalan **60% kecepatan, hilang 40% waktu** `[hitungan terukur]`; scrub mundur pasca-step salah pose | Tak ada loop substep internal; clamp senyap menggantikan pembagian otomatis |
| MOT-04 | FnGenerator: SIN/COS/TAN/SQRT/LN/SINC (6) `DNA_anim_enums.h:77-84`; Cycles per-sisi + Mirror | FnGenerator: Sine/Cosine/Square/Triangle/Sawtooth (`interpolation.rs:899-905`); Cycles 1 mode kedua sisi | Tumpang-tindih kosakata **2/6 = 33%**; mirror asimetris tak terwakili 100% | Katalog fungsi dipilih berbeda dari Blender |
| MOT-05 | Handle `h1/h2` independen, 6 tipe (`DNA_curve_enums.h:180-187`, `DNA_curve_types.h:95`) → **36 kombinasi** sisi | Satu `handle_type` per keyframe, 5 tipe (`interpolation.rs:31-43`) | Kombinasi terwakili **5/36 ≈ 14%**; kombinasi asimetris (Free+Auto) 0% | Tipe disimpan per-keyframe, bukan per-handle |
| MOT-06 | Action→Layer(influence+mixmode)→Strip→Channelbag per slot_handle `DNA_action_types.h:1217-1302` | `ActionClip` 1 frame_range + `BTreeMap<String,bag>` (`action.rs:67-81`) | Layer/mixmode/multi-ID-per-strip: **0** terwakili; slot kosong diam-diam jadi `"default"` | Model action disederhanakan ke clip tunggal |
| MOT-07 | — (Blender core sendiri tak punya retarget: grep = 0 `[terukur]`; BVH/space_clip di luar sparse) | Kernel BVH/NCC/PnP/BA/retarget ada, pemanggil produksi **grep = 0** | Pemakaian produksi **0%** untuk 4 jalur | Kernel selesai tanpa endpoint/tool/slot scene |
| MOT-08 | Meshing levelset Mantaflow Improved/Union `DNA_fluid_types.h:197-201`; cache domain persisten | Naive surface-nets dari phi + tanpa ekspor `.vdb` — diakui header `fluid_liquid.rs:14-22` | Topologi meshing beda pada resolusi sama `[perkiraan: artefak quad lattice]`; cache persisten **0 format** | Mesher lawas dipilih; serialisasi grid ditunda |

### 8.4 Material

| ID | Harusnya (Blender) | Sekarang (Aetheria) | Perkiraan besar GAP | Kenapa |
|---|---|---|---|---|
| MAT-01 | Principled **34 socket** (termasuk SSS×5, Coat×5, Transmission×3, Sheen×3, ThinFilm×2, Normal, Tangent) `node_shader_bsdf_principled.cc:node_declare` | IR **7 field** (`ir.rs:1112`); evaluator membuang metallic/roughness/ior/alpha yang terhubung (`evaluator.rs:2336` `..`) | Socket hilang **27/34 ≈ 79%**; dari 7 field sendiri, **4/7 ≈ 57%** input terhubung diabaikan senyap | IR dipersempit lalu `OutputSlots` mengambil roughness/metallic dari node terpisah — input Principled tak dibaca |
| MAT-02 | Graf dieksekusi GPU oleh material compiler (`source/blender/gpu` — di luar sparse, tidak terverifikasi detailnya) | `compile_graph_wgsl` 0 pemanggil produksi (grep repo `[terukur]`); Noise/ImageTexture/dkk. masuk daftar `[CHECK]` penolakan (`wgsl.rs:1-17`) | Eksekusi graf di GPU produksi **0%**; ±17 jenis NodeOp inti prosedural/tekstur ditolak jalur GPU | Codegen berhenti di unit test; tak ada invocation per-fragment di `render-gpu` |
| MAT-03 | Brick: ±9 input (Color1/2, Mortar, Mortar Size/Smooth, Bias, Brick Width, Row Height, Scale…) + 2 output `node_shader_tex_brick.cc:declare` | `brick_2d(u,v,0.08,seed)` — mortar konstanta hardcoded (`evaluator.rs:712-714`); Checker/Environment tanpa NodeOp | Parameter Brick hilang **≈89%** (9→1); Checker/Environment **0** | Tekstur khusus dilebur ke `NoiseKind` internal berparameter tetap |
| MAT-04 | Bake pass filter 8 flag: Emit/Diffuse/Glossy/Transmit/SSS/Direct/Indirect/Color `DNA_scene_types.h:581-592` | `MeshMapKind` geometri/transfer saja (`maps.rs:23-41`); konsep shading-pass tidak ada | Flag pass-filter terimplementasi **0/8** | Baker material CPU tak punya evaluasi shader path-traced (milik `render-cpu`) |
| MAT-05 | Encode sRGB piecewise sejati (`draw_colormanagement.bsl.hh:13`) | `pow(c,1/2.2)` dua arah (`toon.wgsl:149-166`) | `[hitungan terukur]` galat encode: linear 0,01 → **+23,5%** relatif (0,1233 vs 0,0999); 0,05 → +3,4%; 0,18 → −0,6%; 0,5 → −0,8% | Aproksimasi gamma 2.2 menggantikan transfer piecewise di jalur toon |
| MAT-06 | ImageTexture: output Color+Alpha, UDIM per-tile, sequence per-frame (`node_shader_tex_image.cc:102-109`) | `pixels: Vec<[f32;3]>` tertanam saja — tanpa alpha/path/UDIM/mipmap (`ir.rs:305-321`) | Kanal alpha **0/1**; referensi file eksternal 0; tile UDIM 0 | Buffer graf hanya membawa swatch RGB tertanam |
| MAT-07 | Generated = koordinat bbox 0..1; LightPath per-jenis ray; Wireframe barycentric | Generated == Object mentah, Camera == world pos, Window == UV (`evaluator.rs:1393-1413`) | Skala pola meleset sebesar **1/ukuran bbox** `[perkiraan: objek 10 m → pola 10× terlalu besar]` tanpa penanda runtime | `SurfaceSample` tak membawa bbox/barycentric ke evaluator |
| MAT-08 | 106 register node shader; node teksur multi-output Color+Fac; output material menerima Normal | ±15 node tak ada (Mapping/UVMap/VertexColor/…); `OutputSlots` **tanpa slot normal** (`ir.rs:1741-1754`) | Katalog hilang **≈14%** (15/106); jalur NormalMap→output efektif **0** selain turunan ketinggian | Node prioritas pakai belum ditambah; slots tak diperluas |

### 8.5 Render

| ID | Harusnya (Blender) | Sekarang (Aetheria) | Perkiraan besar GAP | Kenapa |
|---|---|---|---|---|
| REN-01 | MNEE: koneksi manifold ke lampu via permukaan bias, solver Newton maks 64 iterasi (`mnee.h`) | Forward photon map 6.144 photon/pasangan, query hanya di bounce difus (`caustics.rs:95`, `trace.rs:604`) | Teknik MNEE **0**; caustics tetap estimator kepadatan — noise pada SPP sama `[perkiraan kualitatif dari kelas estimator]` | Hanya photon map yang diimplementasikan di integrator |
| REN-02 | Bounce di-sample dari field guiding OpenPGL (`guiding.h:687-692`) | Field ada, integrator 0 panggilan (grep `path_cycles/` = 0) | Sampel ter-guiding **0%**; config `guiding_*` tanpa efek | Integrasi sampler tak pernah disambung |
| REN-03 | Triangle light sampling + light tree adaptif (`light.h:207`) | `LightSampler` hanya lampu analitik (`sampling.rs:100`); mesh emissive hanya via tabrakan BSDF | Kontribusi NEE dari emitter mesh **0** (panel/jendela sangat bising); `LightTree` produksi 0 caller | Daftar triangle emissive tak pernah dibangun |
| REN-04 | OIDN asli + aux lengkap (7 pass `types.h:448-456`) | Tiruan OIDN pure-Rust; aux terpakai albedo+normal saja (`oidn_denoise.rs:17`) | Aux hilang **5/7 ≈ 71%** (specular-albedo/roughness/depth/motion tak dihasilkan) | Tanpa dependensi OIDN; buffer specular-albedo tak ditulis integrator |
| REN-05 | EEVEE raytrace Hi-Z per-tile + denoise temporal ber-history (`eevee_raytrace.hh`) | GPU linear SSR; CPU maks **14 langkah** lurus (`fast_eevee.rs:962`) | Refleksi off-screen **0**; jangkauan trace CPU 14 step vs piramida Hi-Z penuh | Tak ada piramida Hi-Z maupun history reprojection |
| REN-06 | Virtual shadow paging per-tile; clustered lights ratusan (`eevee_shadow_page_allocate.bsl.hh`) | `extra_lights[8]`, shadow maks 5, CSM 3×1024², point **1 VP 110°** bukan cube (`csm_shadows.rs:7-10,129`) | Lampu ekstra >8 terpotong **100%**; bayangan point hanya **1/6 arah** (satu wajah dari cube) | Array uniform tetap, bukan paging/clustering |
| REN-07 | 56 pass terisi ke film buffer → EXR multilayer (`types.h` `PASS_*`) | Registry 56 nama; writer **19 channel**; readback GPU **5 buffer** (`encode.rs:813`, `types.rs:160`) | Polulasi nyata **19/56 ≈ 34%** channel; GPU 5/56 ≈ 9% | Loop Path hanya mengisi mist/position/uv/material_id + buffer lama |
| REN-08 | Satu view transform OCIO default `"AgX"` (`scene.cc:260`) | 4 perilaku: AgX CPU, kurva anime GPU, AgX medoid opt-in default off, Reinhard wavefront | Look antar-backend bisa beda `[perkiraan: ΔE beberapa poin pada highlight jenuh — tak terukur di audit ini]`; jumlah jalur divergen **4 vs 1** | Tiap pipeline menulis tonemap sendiri; tak ada otoritas tunggal |

### 8.6 Audio

| ID | Harusnya (target yang dijanjikan skema Aetheria sendiri; Blender tak punya mastering LUFS di `sound.cc`) | Sekarang (Aetheria) | Perkiraan besar GAP | Kenapa |
|---|---|---|---|---|
| AUD-01 | Duck BGM di bawah voice (storyboard menargetkan musik **−9 dB**, attack 40 ms/release 280 ms `storyboard_mixer.py:233-287`) + loudnorm I=-16/-14 | Mux MP4 hanya `amix normalize=0` (`video_export.rs:559-573`); grep `loudnorm` di scene-core = 0 | Atenuasi duck di mux final **0 dB vs target −9 dB** → celah **9 dB**; loudnorm diterapkan **0** | Flag skema hanya ditulis JSON; filtergraph produksi tak mengkonsumsinya; duplikasi di `assembly.rs` |
| AUD-02 | Satu target loudness terukur (klaim tertulis Aetheria: **−14 LUFS**, `ARCHITECTURE.md:33`) | Limiter sample-peak −1,0 dB (`voicebox_engine.py:578-588`); pengukuran LUFS terhitung **0**, true-peak detector 0 | Deviasi loudness **tak terukur/tak terbatas secara konstruksi** (tak ada meter); ambiguitas target −14 vs −16 = **2 LU** | "LUFS" diimplementasikan sebagai nama limiter peak, bukan pengukuran BS.1770 ter-gate |
| AUD-03 | Satu jalur scene→mixdown (`sound.cc:806-829` pola Blender) | 3 jalur: storyboard Python (hidup), Rust sequencer (0 caller produksi), ffmpeg mux; `mixing/preview_engine` hanya test | Jalur Rust pitch/3D/loudness mencapai MP4 **0%** | Tiga implementasi tak pernah dikonsolidasikan ke satu owner |
| AUD-04 | Dependensi terpin + lokal (target reproduksibilitas; Blender tak relevan) | `requirements-ci.txt` hanya pin numpy+opencv; ±6 impor audio tak terpin; VoxCPM remote timeout **180 s**; binary hardcoded `"python"` | Paket tak terpin **±6**; satu jalur Kokoro tanpa fallback → ImportError = gagal total | Pin tak pernah ditulis; resolusi interpreter dari PATH |
| AUD-05 | Envelope lip-sync dari energi audio asli (inti RMS nyata `sfx_engine.py:757-774`) | Fallback `.words.json` = konstanta **0,25 / 0,82 / 0,05** (`video_export.rs:890-892`); dua aligner ambang 0,004/5% vs 0,015/14% | Saat jeda, mulut membuka **0,82** (skala 0..1) padahal energi ≈0 → galat hingga **0,82** pada jalur fallback | Metadata kata tanpa levels diganti konstanta; dua aligner tak disatukan |

### 8.7 Internal (ringkas — detail di §6)

| ID | Perkiraan besar masalah (bukti hitung/grep) |
|---|---|
| INT-01 | `dag.rs` 8.507 baris, satu fungsi ±2.467 baris; 15 berkas teratas >2.000 baris `[terukur]` — norma 1-fitur-1-berkas dilanggar pada ≥15 file |
| INT-02 | `lipsync_bake`: pemanggil produksi **0** `[terukur grep]` |
| INT-03 | Filtergraph mux ditulis **2×** (`video_export.rs` + `assembly.rs`) |
| INT-04 | Modul publik zero-eksternal: 8 di conditioning + `print` geometry (+sebaran `pub mod` lain) `[terukur]` |
| INT-05 | Implementasi BVH **6** (4 f64 tumpang-tindih termasuk 2 di crate geometry yang sama) |
| INT-06 | Test vakum murni **2 dari 1.782** (0,1%) `[terukur]` — bukan masalah sistemik |
| INT-07 | Rust: `thread_rng`/seed-waktu/`par_iter` = **0** `[terukur]` (bersih); risiko tersisa 1 jalur Python tak ter-seed + partisi paralel bergantung jumlah core mesin |
| INT-08 | ≥3 mismatch dokumen↔kode terverifikasi (klaim SELESAI vs deviasi sendiri; LUFS; instruksi wasm `--release`+path mati) |

**Cara membaca kolom "Perkiraan besar GAP":** angka dari probe/eksekusi ditandai `[terukur]`; angka yang diturunkan dari konstanta kode (clamp, ambang, hitungan baris) ditandai `[hitungan]` bila eksplisit; ekstrapolasi (mis. subsurf L4–L6) ditandai `[perkiraan]`. Besar GAP yang **tidak** dapat diangka tanpa eksekusi runtime Aetheria (mis. ΔE tonemap REN-08, deviasi LUFS AUD-02) dinyatakan apa adanya sebagai tak terukur — bukan dikarang.

## 9. Re-audit (14 Des 2026, HEAD `2efee03b` — 21 commit sejak audit awal `255189e6`)

Metode: sub-agent per domain membaca kode terkini; **setiap klaim FIXED dari sub-agent divalidasi silang oleh auditor utama** (grep/read langsung) sebelum dicatat di sini. Tepi GP yang berubah sejak audit awal didominasi kampanye GP M0–M8; domain non-GP (geometry non-GP, rigging, motion, material, audio, conditioning) **tidak berubah sama sekali** menurut `git diff --name-only 255189e6..HEAD` `[terukur]` — semua file berubah adalah GP/gbuffer/compositor-AOV/rig2d. Domain di bawah terisi bertahap begitu sub-audit + validasinya selesai.

### 9.1 Material + Render — SELESAI divalidasi `[terukur]` (grep/read auditor utama)

| ID | Verdict re-audit | Bukti validasi (utama) | Sisa gap |
|---|---|---|---|
| MAT-01 | **PARTIAL** | `evaluator.rs:2336` masih `Principled { base_color, emission, emission_strength, .. }` (dibaca langsung) | 7 field vs 34 socket; metallic/roughness/ior/alpha terhubung tetap dibuang senyap. Kemajuan parsial hanya di jalur glTF↔render-cpu `OpenPbrParams`, terputus dari graf material & render-gpu |
| MAT-02 | **STILL OPEN** | Grep `compile_graph_wgsl` repo = 5 hit: definisi `wgsl.rs:336`, re-export `lib.rs:50`, 3 test sendiri (`1017,1035,1058`) — 0 pemanggil produksi `[terukur]` | Sama persis dengan audit awal |
| MAT-03 | **STILL OPEN** | `evaluator.rs:712-714` masih `wave_3d(…,2.5,…)`, `gabor_2d(…,0.45,1.2,…)`, `brick_2d(…,0.08,…)` (sub-agent, konsisten dgn pembacaan awal) | Brick/Checker/Wave/Gabor/Environment tanpa NodeOp berparameter |
| MAT-04 | **STILL OPEN** | Grep `PASS_FILTER\|pass_filter` di `core/material/src` = **0** `[terukur]` | 0/8 pass filter; baker tetap peta material/geometri |
| MAT-05 | **STILL OPEN** | `pow(…,2.2)` masih di `toon.wgsl:150,154`, `toon_gbuffer.wgsl:165,169`, `wavefront.rs:237`; `agx_tonemap: false` default `render_settings.rs:274` `[terukur]` | 4 jalur divergen utuh (REN-08 akar sama) |
| MAT-06 | **STILL OPEN** | `ImageTextureData.pixels: Vec<[f32;3]>` tanpa alpha/path/UDIM (sub-agent `ir.rs:291-321`) | Sama persis |
| MAT-07 | **STILL OPEN** | Generated==Object mentah, LightPath=camera-ray, Wireframe=0 (`evaluator.rs:1393-1448`) | Sama persis |
| MAT-08 | **STILL OPEN** | Mapping/UVMap/VertexColor/… tetap absen dari `NodeOp`; `OutputSlots` tanpa slot normal | Sama persis |
| REN-01 | **STILL OPEN** | Grep MNEE/manifold di render-cpu = 0; photon map saja (`caustics.rs`, `trace.rs:604`) | Sama persis |
| REN-02 | **STILL OPEN** | Header `guiding.rs:13-15` mengakui follow-up; grep `path_cycles`=0 | Sama persis |
| REN-03 | **STILL OPEN** | `LightSampler` analitik saja; `LightTree::build` hanya di test | Sama persis |
| REN-04 | **STILL OPEN** | OIDN tiruan pure-Rust; aux specular-albedo tetap hanya nama registry | Sama persis |
| REN-05 | **STILL OPEN** | Grep Hi-Z di render-gpu = 0; SSR linear 16 step di `medoid_resolve.wgsl:328` | Sama persis (TAA ada ≠ temporal denoise) |
| REN-06 | **STILL OPEN** (umum) | `extra_lights: array<GbLightUniform, 8>` (`toon_gbuffer.wgsl:43`), `MAX_EXTRA_SHADOW_LIGHTS=5`, `SHADOW_ARRAY_SIZE=1024` (`csm_shadows.rs:8-10`) `[terukur]` | Batas umum tak berubah; pool 128 hanya milik GP (di bawah) |
| REN-07 | **PARTIAL** | EXR tetap `[(&str,u32); 19]` (`encode.rs:813`) `[terukur]`; GP AOV kini ter-wire ke DAG (`dag.rs:1718`, `export.rs:191-207` per sub-agent) | Pass umum tetap 19 channel & 5 buffer GPU; AOV GP RGBA8 (bukan HDR), backend DAG hardcode CPU, absen di jalur JolteonCpu |
| REN-08 | **STILL OPEN** | Lihat MAT-05: 4 kurva divergen, AgX GPU opt-in default off `[terukur]` | Sama persis |

**Klaim GP-render dari commit M4/M6 — tervalidasi FIXED terbatas GP:**
- Pool lampu GP **128**: `GP_LIGHT_MAX=128` (`gp_strokes.rs:41`), WGSL `array<GpLight,128>` ×2 (`:684,823`) `[terukur]` — tidak menaikkan batas GBuffer umum REN-06.
- SMAA 3-pass GP: `GP_SMAA_EDGE/WEIGHT/BLEND_WGSL` (`gp_strokes.rs:1355,1414,1539`), pipeline dibuat di `gbuffer_pass/pipeline.rs:1520-1526`, dieksekusi di `draw_gp_strokes:2261` `[terukur]` — di atas supersample 2× yang tetap ada; weight analitik `SMAA_MAX_SEARCH=8`, bukan LUT standar.
- GPU FX ping-pong: target `gp_fx_ping_view` (`types.rs:172-173`), dipakai `gp_strokes.rs:2395`, gated `has_normal && !fx_range.is_empty()` — ter-wire produksi; parameter scene→GPU sebagian hardcoded aproksimasi (Glow threshold 0,05, Rim offset tetap, Swirl center 0,5,0,5 per sub-agent `export.rs:584,600,617`).
- Holdout per-layer + multi-mask GP: ter-wire per sub-agent (`export.rs:812`); cap loop 64 layer.

### 9.2 Rigging + Motion — SELESAI divalidasi `[terukur]`

**Headline: 0 FIXED, 0 REGRESSED, 14 STILL OPEN, 2 PARTIAL (nuansa).** Bukti terkuat `[terukur]`: `git diff --name-only 255189e6..HEAD -- core/rigging core/motion` = **0 berkas berubah** (divalidasi auditor utama) — kedua kernel byte-identical dengan revisi yang diaudit; sentuhan terakhir 2026-12-12 (`58a65322` skeleton, `28e1b05a` overlay). Satu-satunya perubahan scene-core di jalur ini adalah GP (`evaluation.rs` bergeser nomor baris, pola temuan tetap: `evaluation.rs:1150` `weight.clamp(0.0,1.0)` + `:1158` `bank.apply_in_place(...)` `[terukur grep auditor utama]`).

| ID | Verdict | Bukti kini (sub-agent + validasi) | Sisa gap |
|---|---|---|---|
| RIG-01 | STILL OPEN | `skeleton.rs:312-318` doc mengakui roll "not yet folded into `evaluate_world_poses`"; FK `:1558-1679` tak membaca roll | Sama persis |
| RIG-02 | STILL OPEN | Produksi hardcode `true` (`evaluation.rs:1254-1260`, `rig_core_bridge.rs:185`); `build_skinned_mesh_data_with_poses_mode` 0 caller di luar berkasnya | DqsScaled/CoR/stack/B-Bone/envelope tetap yatim |
| RIG-03 | STILL OPEN | `rig_scene.rs:130-141` rebuild entry default (`enabled=true, influence=1, World/World, constinv=None`) | Urutan+metadata stack tetap dibuang tiap `evaluate()` |
| RIG-04 | STILL OPEN | `DriverInstance` tanpa field ekspresi (`driver_system.rs:128-138`); `banks_clone` dibuang (`rig_scene.rs:153-162`); dua sistem driver paralel | Ekspresi 0; driver→shapekey tetap tak mencapai render |
| RIG-05 | STILL OPEN | `skinning.rs:319-325` `n > 1500` → heuristik; BBW fallback sama `:563-591` | Sama persis |
| RIG-06 | STILL OPEN | `evaluation.rs:1150` clamp(0,1) + `:1158` `apply_in_place` (mask None) `[terukur]`; `evaluate_timeline` 0 caller produksi | Slider negatif & mask vgroup tetap mati di produksi |
| RIG-07 | STILL OPEN | iTaSC tanpa pole (`ik_itasc_skeleton.rs:16-30,103,125` target pra-solve); FABRIK Euler pasca-solve | Sama persis |
| RIG-08 | STILL OPEN | `PoseLibrary` di luar `RigSystem`, blend clamp 0..1, 0 caller; lookdev inline Mix-saja vs kernel `weight_paint_stroke` | Sama persis |
| MOT-01 | STILL OPEN | `overlay.rs:673` `HoldForward => {}` lalu `played % cycle` (`:681`) | Mitigasi parsial hanya `hold_before` gate strip pertama (`:891`) |
| MOT-02 | STILL OPEN | `evaluate_at` 0 referensi particle/softbody/hair/volume (grep); `SimulationWorld` hanya jolt+cloth (`world.rs:39-40`) | 4 subsistem tetap tak disampling produksi |
| MOT-03 | STILL OPEN | `step.rs:14` `dt.clamp(1e-4, 0.05)` senyap; satu `update(dt)`; substep loop hanya di tick motion-core, bukan jalur scene-core | Sama persis (+caller loop bukan fix di `update()`) |
| MOT-04 | **PARTIAL** (koreksi sub-agent) | `FnGeneratorKind` = Sine/**Cosine**/Square/Triangle/Sawtooth (`interpolation.rs:899-905`) | Cosine memang sudah ada (temuan awal sudah mencatat overlap SIN/COS 2/6); sisa: TAN/SQRT/LN/SINC, Cycles per-sisi+Mirror, Stepped flags |
| MOT-05 | STILL OPEN | Satu `handle_type`/keyframe (`interpolation.rs:123`), 5 tipe; Aligned dari chord (`:515-530`) | Sama persis |
| MOT-06 | STILL OPEN | `ActionClip` tanpa layer; `slots: BTreeMap<String,bag>` (`action.rs:71-84`); `""→"default"` (`:129-201`) | Runtime `MotionLayer` weight/blend ada tapi bukan model Action-layer |
| MOT-07 | STILL OPEN | Kernel BVH/PnP/BA/track/retarget ada; grep pemanggil di scene-core/studio-host/apps = **0** | Sama persis |
| MOT-08 | **PARTIAL** (koreksi sub-agent) | Fluid tetap surface-nets + Jacobi (`fluid_liquid.rs:13,21-22,1075`) | Nuansa baru: writer OpenVDB generik **ada** di render-cpu (`vdb_volume.rs:327,684`) tetapi fluid tak memakainya; klaim "tanpa ekspor .vdb oleh fluid" tetap benar, "tak ada writer sama sekali" tidak |

### 9.3 Geometry (non-GP) + GP Geometry — SELESAI divalidasi `[terukur]`

**GEO-01…GEO-09: 0 FIXED — semuanya STILL OPEN.** Bukti deterministik `[terukur]`: `git diff --name-only 255189e6..HEAD -- core/geometry/src/core core/geometry/src/modifiers core/geometry/src/lang core/conditioning` = **0 berkas** (divalidasi auditor utama); spot-check: `stack.rs:100-111` masih `clamp(1, 3)` + `then_some(55.0)`, `create.rs:94` masih `"ico_sphere" => make_sphere(size*0.5, 12, 8)`, `dyntopo.rs:118` masih `nf.uvs.clear()`. Catatan nuansa sub-agent GEO-09: `icosphere_mesh` sejati ada di GeoNodes (`graph.rs:1788`, mendahului audit) tetapi tak ter-wire ke jalur ops — verdict tetap STILL OPEN untuk jalur yang diaudit. GEO-06 menemukan dua lantai decimate berbeda (0,05 di `decimate.rs:23` vs 0 di `topology_apply.rs:1477`) — inkonsistensi internal baru, tetap 1 mode QEM.

**GP geometry (K-GP di geometry/scene): 2 FIXED, 6 PARTIAL, 2 STILL OPEN** (validasi auditor utama pada yang bertanda ✓):

| ID | Verdict | Bukti kini | Sisa gap |
|---|---|---|---|
| K-GP5 fill | PARTIAL | Self-intersection splitting kini ada+ter-wire ke render fill (`fill.rs:118-227`, dipanggil `:317`); flood `_ex` (leak-abort+holes) **0 caller produksi** — grep auditor utama: hanya definisi `flood.rs:320`, test `:828,836`, re-export `mod.rs:27` ✓ | Triangulasi fill tak memakai flood; scene wrapper masih outer-loop saja; header `fill.rs:6-8` basi ("not split") |
| K-GP8 interpolate | PARTIAL | `CustomCurve` ada (`interpolate.rs:118,446` + test) ✓ `[terukur]`, **tetapi** semua caller produksi `GpInterpolateParams::default()` — `evaluation.rs:424` `[terukur]` | Easing ke-12 tak terjangkau datablock/eval/LLM; implementasinya smoothstep antar-knot, bukan evaluasi Curve datablock |
| K-GP10 sculpt/weight | PARTIAL | 4 mode weight paint di geometry (`sculpt.rs:245-343` + test) tanpa wrapper scene/LLM; handle digerakkan Smooth/Grab/Pinch/Twist, tidak Randomize/Push/Clone (Clone tak meng-offset handle) | Weight paint unwired; 3 sculpt mode tertinggal |
| K-GP18 trace | PARTIAL | Potrace corner-preserving + centerline kini ada di geometry (`flood.rs:533-785`); scene hanya memanggil marching-squares lama | Potrace/centerline unwired; **mode Sequence tetap absen** (API single-image saja) |
| K-GP19 kurva | PARTIAL (hampir lengkap) | HandleTypes resolver (`curve_eval.rs:89-255`) + NURBS rasional cyclic penuh (`:257-408`) + ter-wire via `evaluated_points` scene (`mod.rs:417-448`) | Tak ada knot-vector arbitrer (mode-generated), tak ada AutoClamped; evaluator `_ex` sendiri tak menegakkan handle-type (pre-resolve sisi scene, bypass oleh pen tool) |
| K-GP21 boolean GP | PARTIAL | Collinear/T-junction kini di-split (`boolean.rs:121-345` + test) | Koplanar diasumsikan (proyeksi senyap ke bidang A, tanpa cek); containment tetap even-odd, bukan winding number |
| K-GP22 edit ops | **STILL OPEN** | Grep extrude/join_fills/separate_fills/texture_gradient di scope GP = **0 hit** (HEAD maupun dirty) | Klaim M3 parity untuk subset ini tidak terbukti di kode |
| K-GP27 guides | **STILL OPEN** | 5 snap kinds saja; settings manual `center:[f32;2]`; grep automerge/paint_on_back/create_weights = 0 | Referensi Cursor/Custom/Object + ketiga flag tetap absen |
| GP-Armature (stack) | **FIXED** ✓ | Varian `modifiers.rs:389-396`, eksekusi urutan stack `apply_with_poses :2278-2294`, caller produksi `evaluation.rs:526` (sub-agent; pola Armature terkonfirmasi grep auditor utama `:2077,2223,2278,2320`) | Dilewati di jalur tanpa pose (by design, terdokumentasi) |
| GP-LineArt (stack) | PARTIAL | Varian ada (`modifiers.rs:398-400`) tetapi **di-skip di semua jalur stack**: `:2078, 2224, 2267, 2321` `[terukur grep]`; engine analitik BVH standalone nyata (`lineart.rs:85-419`), hanya ter-wire via tool LLM | Klaim "26/26 stack" benar nama, salah eksekusi untuk LineArt |
| GP falloff curve | **FIXED** | Field `modifiers.rs:59`, `eval_curve :143-172`, blend per-point semua jalur apply + test | Piecewise-linear antar-knot (tanpa handle Bézier seperti Blender) — minor |

### 9.4 Audio + Internal — SELESAI divalidasi

**AUD-01…05: semua STILL OPEN. INT-02…08: STILL OPEN (INT-01 PARTIAL, INT-05 REGRESSED).** Validasi auditor utama `[terukur]`: grep `sidechaincompress|loudnorm` di `core/scene-core/src` = **0**; hitung baris terkini `dag.rs` **8.536** (naik dari 8.507), `grease_pencil/mod.rs` **5.100** (turun dari 6.052 — split ke `modifiers.rs` 2.672 + `io.rs` 1.530 + `lineart.rs` 755 + `fx.rs` 394), `algos.rs` 4.326 & `skinning.rs` 3.673 identik; daftar `*bvh*.rs` kini 6 berkas + sistem `conditioning/src/bvh/` + **BVH ke-7 baru** `GpLineArtBvh` (`lineart.rs:88`, terkonfirmasi grep) → INT-05 naik kelasnya ke REGRESSED secara hitungan sistem.

| ID | Verdict | Bukti kini | Sisa gap |
|---|---|---|---|
| AUD-01 | STILL OPEN | Mux tetap `adelay,volume`+`amix normalize=0` (`video_export.rs:541-573`); skema `definition.rs:67-74` tetap menjanjikan duck+loudnorm; flag hanya ke JSON `audio_mix` | Duck final 0 dB (target storyboard −9 dB); loudnorm 0 |
| AUD-02 | STILL OPEN | Aproksimator `20·log10(RMS)` "K-weighting deferred" (`audio_mix.rs:380-384`) tetap 0 caller produksi; limiter peak −1,0 dB; target −14 vs I=−16 tetap ganda; tak ada oversampling true-peak | Sama persis |
| AUD-03 | STILL OPEN | `mixdown_stereo` dll. hanya dipanggil test sendiri (`audio_mix.rs:520-617`); 3 jalur utuh | Sama persis |
| AUD-04 | STILL OPEN | `requirements-ci.txt` tetap hanya numpy+opencv; `locate_python_binary()` ada tapi **0 caller**; `"python"` hardcoded di 5 titik; VoxCPM remote HF timeout 180 s | Sama persis |
| AUD-05 | STILL OPEN | Konstanta 0,25/0,82/0,05 tetap (`video_export.rs:890-892`); dua aligner tetap; `random.random()` tak ter-seed (`sfx_engine.py:44`) | Sama persis |
| INT-01 | PARTIAL | GP split nyata (mod.rs −952 baris) `[terukur]`; `dag.rs` justru tumbuh +29; 3 raksasa lain identik | Norma 1-fitur-1-berkas belum pulih di file terbesar |
| INT-02 | STILL OPEN | `lipsync_bake` hanya deklarasi + berkas sendiri + test internal | Mati total tetap |
| INT-03 | STILL OPEN | Filtergraph ganda verbatim `video_export.rs:541-573` vs `assembly.rs:198-223` | Sama persis |
| INT-04 | STILL OPEN | 8 modul conditioning zero-eksternal tetap `pub mod`; `geometry::print` tetap 0 produksi (hanya test lama) | Sama persis |
| INT-05 | **REGRESSED** | Sistem BVH 6→**7** (`GpLineArtBvh` baru, `lineart.rs:88` `[terukur]`) | Konsolidasi tak terjadi; hitungan naik |
| INT-06 | STILL OPEN | Kedua test vakum identik substansinya (kiro smoke; furnace eprintln-only) | Sama persis |
| INT-07 | STILL OPEN | `sfx_engine.py:44` tak ter-seed; partisi `parallel.rs:115-145` bergantung `available_parallelism` | Sama persis (Rust tetap bersih) |
| INT-08 | STILL OPEN | 3 spot-check lama utuh: K-CMP16/K-WF10 "SELESAI" vs deviasi sendiri; klaim −14 LUFS; header wasm `--release`+path mati; tautan GEOMETRY hilang; pin `065ab41f` | Sama persis |

### 9.5 GP Datablock/scene-core (re-audit deep-dive) — SELESAI divalidasi

Verdict deep-dive **lebih ketat** dari ringkasan sub-agent AUD/GP-scene pada GP-01/GP-03/GP-04 (yang semula FIXED) — auditor utama memvalidasi yang bertanda ✓ dan memakai verdict ketat.

| Klaim | Verdict | Bukti validasi | Sisa gap |
|---|---|---|---|
| LayerGroup | **PARTIAL** ✓ | `GpLayerGroup` (`mod.rs:620`), `parent_group:684`, `layer_groups: Vec:1258`, ancestor-walk cycle-guard `:1299-1321`, dipakai eval (`evaluation.rs:469,505`) `[terukur grep]` | Flat vec + pointer nama (bukan pohon children); tanpa collapse/expanded; io group-visibility baru ada di **working tree dirty**, HEAD io masih abaikan group |
| Frame duration | **PARTIAL** ✓ | Field `duration:555`; gap ditegakkan di `strokes_at:777-781` + test `:4987`; **tetapi** `strokes_at_interpolated_f64:834-836` clone exact-frame **tanpa cek duration** (dibaca langsung auditor utama), dan jalur produksi memakai fungsi interpolasi itu (`evaluation.rs:518`) | Gap frames tak berlaku di jalur render normal bila ada keyframe berikutnya; method `end()` tetap tak ada |
| DrawingReference | **PARTIAL** | `GpDrawing:534`, `drawing_id:558`, `resolved_strokes:564-575`, map `:1255`; eval materialisasi clone (`evaluation.rs:477-490`); io resolve baru di WT | `strokes` per-frame tetap disimpan (duplikasi); resolve-by-clone tiap eval; id hilang → fallback senyap ke strokes own (bisa kosong di HEAD io) |
| Point opacity + HandleType | **PARTIAL** | Opacity dipakai di render alpha (`mod.rs:1470-1487`); HandleType disimpan `:89-92` + resolve di `evaluated_points:417-437` | `point_fill_id` **stored-only** — grouping fill tetap memakai stroke `fill_id`; sub-klaim opacity/handle FIXED, fill_id per-point STILL OPEN |
| NURBS weights/knots/cyclic | **PARTIAL** | `point_weights:336`, `nurbs_order/knots_mode:330-333`; rasional+cyclic di geometry (`curve_eval.rs:257-408`) | Knot **vector arbitrer tak disimpan** (hanya mode); weights di level stroke (Vec sejajar), bukan field point |
| `gp_parameters` "full" | **PARTIAL** | Kini applies db/layer/material + 17 mapping modifier index-based (`evaluation.rs:1423-1632` + test); **path `fx:` zero konsumen** — `gp_apply_shader_fx` dan `gp_shader_fx_to_gpu` tak pernah menerima `gp_parameters` | Kata "full" pada commit overclaim; field tak dikenal dibuang senyap |
| Onion M6 | **PARTIAL** | Filter frame_type kini di semua mode (Absolute prefilter + per-layer recheck, test 3 mode); flag bernama `use_onion_skinning` (bukan `hide_onion`) | Prefilter Absolute boros (generate-then-drop); nama flag beda dari Blender |
| Multi-mask | **PARTIAL** | Representasi eval tetap **first-mask** (`types.rs:131,141-143`; `evaluation.rs:509-510` "[first mask wins]" dibaca loop export); export GPU/CPU membaca ulang datablock & loop semua mask | Konsumen `gp_strokes` saja hanya melihat 1 mask; multi-mask hidup hanya via bypass export |
| Modifier stack 26/26 | **PARTIAL** ✓ | **26 varian** terhitung (`modifiers.rs:201-402`); Armature eksekusi stack (`apply_with_poses:2278`); `custom_falloff_curve` field+eval+per-point blend+test (FIXED) | **LineArt varian inert** — di-skip di semua jalur (`modifiers.rs:2078,2224,2267,2321` `[terukur grep]`); engine analitiknya standalone via tool LLM; TimeOffset/Shrinkwrap tetap pass terpisah di luar urutan stack |
| Dash cyclic test (dulu gagal) | **FIXED** ✓ | Test `mod.rs:4396` memanggil `gp_dash_stroke_cyclic(&square, 2.0, 1.0)` + assert 1 piece cyclic; trace kode wrap-merge (`modifiers.rs:1509-1515`) menghasilkan itu — **kode & test kini sepakat** (divalidasi baca auditor utama) | Komentar test `:4385` basi ("on=3 off=1") — satu-satunya sisa; merge sempit (kasus tepi lain tetap cyclic:false) |
| Urutan evaluasi | **FIXED** (dengan catatan) | TimeOffset→props→interp→curve→modifier→FX→shrinkwrap→armature→parenting sesuai klaim (`evaluation.rs:502-597`) | Shrinkwrap & armature-datablock selalu pasca-FX (tak interleaved dgn stack); urutan io.rs divergen |
| Material texture/gradient | **STILL OPEN** ✓ | `mod.rs:1093` eksplisit: *"Texture/gradient fill modes are not carried yet (solid only)"* `[terukur grep]` | Sama persis dengan audit GP awal |

### 9.6 GP UI / LLM / Export — SELESAI divalidasi

| Klaim | Verdict | Bukti validasi | Sisa gap |
|---|---|---|---|
| Panel ter-wire ke `UnifiedScene` | **STILL OPEN** ✓ | Grep panel: **0 `invoke`**; state lokal `useState:43`, callback opsional `:22,145,165,176`; caller di `UnifiedWorkstationPage` tetap tanpa props datablock (sub-agent) | Edit hidup/mati di komponen; tak pernah mencapai `grease_pencil_datablocks` |
| Viewport 3D, placement UI, onion/sculpt/pen/boolean UI | **STILL OPEN** | Panel tetap canvas 2D 640×400 freehand; toolset hanya draw/clear/hide/scrubber | Kernel ada, permukaan UI nol |
| Tool LLM ada & terdaftar | **FIXED** | 18 action, catalog+dispatch nyata (semua arm terimplementasi) | — |
| `gp_create` | PARTIAL | `create` hanya validasi datablock yang sudah terbentuk (`dispatch.rs:415-443`) | Tak bisa mint datablock kosong dari nama |
| `gp_add_strokes` | FIXED (≈add_stroke) | `dispatch.rs:601-628` | — |
| `gp_bezier_pen` | PARTIAL | Tak ada action pen; Bézier hanya via JSON stroke penuh, jalur fallback membuang handle | Semantik pen-tool tak ada |
| `gp_boolean` | FIXED (≈boolean_strokes) | `dispatch.rs:785-875` dua mode | — |
| `gp_interpolate` | PARTIAL | `evaluate` read-only memanggil interpolasi; tak ada write-back ke frame | Hasil tak pernah ter-materialisasi |
| `gp_set_material` | **STILL OPEN** | Tak ada action (hanya field materialIndex insidental) | Retarget material stroke/layer tak bisa via tool |
| `gp_add_modifier`/`gp_add_fx` | FIXED | `dispatch.rs:629-693` | — |
| `gp_bake_object` | **STILL OPEN** | Grep: hanya kernel disebut di `describe` | Bake 3D→GP tak terjangkau tool |
| `rig2d_place_in_3d` | **STILL OPEN** | API Rust ada (`rig2d_bridge.rs:362`), tool tak bisa memanggil | Placement tak agent-accessible |
| GBNF ada & dipakai | PARTIAL ✓ | File 216 baris + `include_str!` (`mod.rs:13-14`) `[terukur]`; grep: konsumen hanya konstanta + test sinkronisasi (`dispatch.rs:1017-1060`) `[terukur]` | **0 konsumen di session/runtime** — constrained decoding tak terjadi |
| Tool di scene hidup | **STILL OPEN** | Eksekusi atas workspace `.gp.json` (`resolve_isolated_path`); 0 referensi `UnifiedScene` di dispatch | Edit LLM tak menyentuh scene |
| SVG export kamera+Bézier | PARTIAL | Library benar (`project_pt`, `C` handles, `_with_camera`); **semua caller produksi melewati `camera=None`**; varian kamera hanya hidup di test io | Proyeksi kamera mati di produksi |
| SVG import lengkap | PARTIAL | Parser kini M/L/H/V/C/S/Q/T/A/Z + primitif + handle Bézier utuh + test | `transform=` tak pernah diparse; `viewBox` import diabaikan; tanpa `<g>/<use>`/CSS |
| PDF multipage | **FIXED** ✓ | `gp_export_pdf_multipage` (`io.rs:998`) per-frame `/Page`, `/Count`; delegasi `gp_export_pdf:1055`; test `/Count 2` `[terukur grep]` | Kamera produksi tetap `None`; ukuran halaman = bbox per frame |
| GLB fills/materials/cyclic | **FIXED** | Materials per-prim, segmen penutup cyclic, fills mode4 via fill grouping, POSITION bounds + test | `baseColorFactor` selalu putih (warna di COLOR_0); `GpMaterialStyle` tak terbake |
| GPU FX ping-pong produksi | **FIXED** (wiring) ✓ | Pipeline `gbuffer_pass/pipeline.rs:1537-1574`, target `types.rs:172-173`, eksekusi `gp_strokes.rs:2389-2443`, feed `export.rs:527,817` **[terukur sebagian]** | Parameter mapping sebagian hardcoded (Glow 0,05; Rim [3,−3]; Swirl center [0.5,0.5]); hanya jalur WGSL |
| fx.rs stroke-space ganda | PARTIAL | GPU path melewatinya (anti double-apply); CPU/IO/LLM tetap memakainya | Dua implementasi wajib dijaga paritasnya |
| GP AOV ke DAG otomatis | PARTIAL ✓ | Preview: `render_frame_with_backend_ex` → `render_gp_aov_rgba` → `apply_to_rgba8_with_passes` (`export.rs:194,201`) `[terukur]`; **video**: `video_export.rs:678,842` tetap `apply_to_rgba8` (passes kosong, `dag.rs:4628`) `[terukur]` | MP4/GP-node DAG hard-error missing AOV; jalur CPU & mode Disabled tak ter-feed; AOV RGBA8 bukan HDR |
| Rig2D IK terhubung | FIXED (2/3 solver) | Two-bone analitik + FABRIK multi-bone di bridge + test | Kind `Sdls` diam-diam jatuh ke FABRIK (bukan SDLS sejati) |
| Rig2D DrawOrder/SlotSwap | **STILL OPEN** | Bridge hanya sampling joint/link; `draw_order_at`/`slot_swaps` tak pernah dibaca; `z_order` statis, verts z=0 | Event draw-order & swap tak berpengaruh |
| Rig2D cloth XPBD | **STILL OPEN** | 0 referensi cloth di bridge; deform hanya skinned mesh | Sama |
| Rig2D di `EvaluatedSceneFrame` | **STILL OPEN** | Tak ada field Rig2D; dievaluasi saat render dari `clip_time` statis, abaikan `time_s` scene | Animasi Rig2D beku di clip_time manual; tak scrub oleh scene |
| Rig2D di CPU export | **STILL OPEN** | Cabang JolteonCpu tak menangani `rig2d_placements` | Tak terlihat di render CPU/GLB scene |
| Harness M0 = paritas Blender | PARTIAL | **Tak ada golden fixtures Blender di repo**; harness mengassert ekspektasi analitik hardcoded + GPU-vs-CPU smoke (SSIM/finite, count-only) | Bukan angka paritas Blender; generator fixture tak pernah dijalankan/dicommit |

### 9.7 Rekap re-audit — berapa yang sudah fix?

**54 temuan audit awal (GEO 9, RIG 8, MOT 8, MAT 8, REN 8, AUD 5, INT 8):**

| Verdict | Jumlah | ID |
|---|---:|---|
| FIXED | **0** | — |
| PARTIAL | 5 | MAT-01 (maju hanya jalur glTF), REN-07 (AOV GP ter-wire parsial), MOT-04 (nuansa Cosine), MOT-08 (writer VDB generik ada, fluid tak pakai), INT-01 (file GP menyusut) |
| STILL OPEN | 48 | GEO-01…09, RIG-01…08, MOT-01,02,03,05,06,07, MAT-02…08, REN-01…06,08, AUD-01…05, INT-02,03,04,06,07,08 |
| REGRESSED | 1 | INT-05 (BVH 6→7 sistem) |

Penyebab utamanya terukur: `git diff --name-only 255189e6..HEAD` untuk crate non-GP (geometry non-GP, rigging, motion, material, audio, conditioning) = **0 berkas** — 21 commit sejak audit awal seluruhnya kampanye GP, jadi temuan non-GP memang tidak disentuh sama sekali, bukan gagal diperbaiki.

### 9.8 Pembaruan Pelaksanaan Milestone M1–M7 (`9e5bdd3b` .. `cb908104`)

Setelah re-audit `2efee03b`, temuan prioritas utama telah ditutup bertahap dalam 7 milestone terverifikasi dan ter-push ke `origin/main` (detail verifikasi juga dicatat di `BUKTI-PELAKSANAAN-AUDIT.md`):

| Milestone | Commit | ID Ditutup / Ditingkatkan | Ringkasan Perbaikan Nyata & Verifikasi |
|---|---|---|---|
| **M1** | `9e5bdd3b` | `GEO-03a`, `GEO-05a` | Reader/writer PLY + full OBJ `vt`/`vn`/`f v/vt/vn`; dyntopo split/collapse/flip interpolasi UV barycentric. |
| **M2** | `ced971b7` | `GEO-03b`, `GEO-02` | Adapter IO FBX/USD/ABC + per-edge `edge_creases` + semi-sharp Hoppe/DeRose Catmull-Clark subsurf hingga level 6. |
| **M3** | `c225e8ef` | `MOT-01`, `RIG-06`, `RIG-02` | NLA `HoldForward` hold di kedua ujung strip; `ShapeKeyBank::evaluate_timeline`, clamp `min..max` + masker vgroup; dispatch deform mode/stack/mask + auto `DqsScaled` (`motion --lib -- timeline` 40 passed, `rigging --lib -- shapekeys` 6, `deform` 18, `rig_core_bridge_test` 3). |
| **M4** | `569578d6` | `MOT-03`, `MOT-02` | `JoltPhysicsSystem::update` substep loop (default 10) + Baumgarte + snapshot rewind deterministic scrub; `ParticleSim`/`SoftBody`/`HairSystem`/`VolumeGrid3D` diserialisasi & disampling di `UnifiedScene::evaluate_at` -> `EvaluatedSceneFrame` (`jolt` 8, `world` 5, `motion_anim_parity` 10 passed, 1 gagal pra-eksis `kmot_sim8_rigid_body_attach_step_and_bake` pada baseline `c225e8ef`). |
| **M5** | `8c2edb72` | `AUD-01`, `AUD-02`, `AUD-05`, `INT-03` | Seed `generate_noise_sweep(..., seed=0)`; Meter BS.1770-4 `-16 LUFS` & 4× oversampled `-1.0 dBTP` di Python & Rust (`audio_mix.rs`); satu filtergraph shared `configure_ffmpeg_audio_args` (`sidechaincompress` duck VO→BGM + `loudnorm=I=-16:TP=-1.0:LRA=11` + `-ar 48000`); fallback envelope suku kata `.words.json` (`test_voicebox_sync_and_normalizer.py` 6 passed, `audio_mix` 6, `video_export` 3, `llm-runtime --lib -- film_audio` 6). |
| **M6** | `534cb7f9` | `MAT-05`/`REN-08`, `MAT-06`, `REN-03` | Piecewise IEC 61966-2-1 sRGB di `toon.wgsl`, `toon_gbuffer.wgsl`, `shadow_25d.wgsl`, `wavefront.rs` + Blender `agx_tonemap` di `wavefront.rs`; `ImageTextureData` alpha/path/colorspace/`udim_tiles` + Box triplanar blend; emissive triangle NEE + MIS di `path_cycles` (`material --lib` 23 passed, `render-cpu --lib` 43 passed, `render-gpu --lib` 64 passed). |
| **M7** | `cb908104` | `MAT-01`, `MAT-02`, `MAT-08`, `REN-07` | `NodeOp::Principled` 21 socket + propagasi connected sockets ke `EvalResult` & `wgsl.rs`; `OutputSlots::normal` + `Mapping`/`UvMap`/`ColorAttribute` -> tangent normal bake; perbaikan bug sintaks `SKY_HELPERS` `wgsl.rs`; wiring `compile_graph_wgsl` ke `UnifiedScene::bake_materials` + `RigRenderer::{register_material_wgsl, evaluate_material_wgsl_rgba}`; EXR diperluas ke 24 channel sorted ASCII (`normal.X/Y/Z`, `MaterialID`, `Roughness`, `Variance`); AOV `Depth`/`Normal`/`ObjectMask`/`GreasePencil` disuplai ke `CompositorDag` untuk GPU & `JolteonCpu` termasuk `video_export.rs` (`material --lib` 24 passed, `render-cpu --lib -- encode` 3, `core_suite` 14, `unified_scene::export` 3, `video_export` 3; preflight `cargo check --workspace --tests` EXIT=0). |

Sisa temuan di luar cakupan M1–M7 (exact GMP IMesh, MNEE caustics, path guiding, Hi-Z SSR, OIDN ML weights, 128-light GBuffer umum, konsolidasi 3 mesin audio `AUD-03`, pinning deps `AUD-04`, UI panel Studio) tetap dicatat jujur sebagai antrean terbuka berikutnya.

**Temuan GP (di luar 54 di atas):** dari ±30 klaim GP yang dire-audit (§9.3–9.6): **FIXED 9** (Armature stack, custom falloff, pool lampu GP 128, SMAA 3-pass GP, GPU FX wiring, holdout per-layer+multi-mask GPU, PDF multipage, GLB fills, Rig2D IK 2-solver, dash test — 10 hitung kasar termasuk dash), **PARTIAL ±12**, **STILL OPEN ±8** (panel UI, viewport UI, gp_set_material, gp_bake_object, rig2d_place_in_3d, tool live-scene, DrawOrder/SlotSwap, cloth Rig2D, eval-frame Rig2D, CPU Rig2D, K-GP22, K-GP27, material texture/gradient). Pola GP yang tersisa: kernel/library selesai, **wiring produksi terakhir** (UI, scene hidup, video path, CPU path) yang belum.

## Lampiran A. Semua perintah + output mentah

### A.1 `cargo check --workspace --tests` (scratch `git archive` HEAD `255189e6`) `[terukur]`

```text
$ cargo check --workspace --tests   (di salinan scratch, tanpa --release)
    Finished `dev` profile [unoptimized] target(s) in 17m 32s
EXIT=0
warning lines (grep '^warning' pada log lengkap): 85
warning: `geometry` (lib) generated 13 warnings; (lib test) 14 warnings
warning: `material` (lib) generated 7 warnings; (lib test) 7 warnings
warning: `motion` (lib) generated 8 warnings; (lib test) 7 warnings
warning: `render-cpu` (lib) generated 3 warnings; (lib test) 3 warnings
warning: `rigging` (lib) generated 12 warnings; (lib test) 15 warnings
warning: `scene-core` (lib) generated 13 warnings; (lib test) 17 warnings
```

Kompilasi workspace+test **hijau** di HEAD yang diaudit `[terukur]` — artinya GAP di laporan ini bukan "kode tidak kompilasi", melainkan kesenjangan perilaku/wiring terhadap Blender. Test suite penuh tidak dijalankan (hanya check, sesuai mandat tahap eksperimen); klaim lulus-test di laporan paritas lama tetap **tidak terverifikasi** untuk crate di luar yang diuji sesi audit GP sebelumnya.

### A.2 Probe Blender headless `blender -b -P` `[terukur]`

Perintah: `blender.exe -b --factory-startup -P probe_blender.py` (skrip di scratch temp, bukan repo). Output mentah:

```text
PROBE_JSON={"cube_subsurf_l1": {"verts": 26, "faces": 24}, "cube_subsurf_l2": {"verts": 98, "faces": 96}, "cube_subsurf_l3": {"verts": 386, "faces": 384}, "icosphere_sub1": {"verts": 12, "faces": 20}, "icosphere_sub2": {"verts": 42, "faces": 80}, "icosphere_sub3": {"verts": 162, "faces": 320}, "boolean_diff_coplanar_exact": {"verts": 8, "faces": 6, "nonmanifold_edges": 0, "volume": 4.0}}
```

Pembanding Aetheria (dari kode `[dibaca]`, bukan angka eksekusi — eksekusi Aetheria pada input sama tidak dilakukan; lihat Lampiran B butir 3):
- **Boolean coplanar (GEO-01):** Blender EXACT pada dua kubus 2×2×2 sejajar muka, overlap separuh → hasil kubus 1×2×2, volume **tepat 4,0**, 0 tepi non-manifold. Aetheria pada kasus yang sama menempuh jalur float+perturbasi operand hingga ~1e-4×skala (`ops.rs:140-162`) — garansi volume eksak tidak ada secara konstruksi; jalur exact hanya fallback sesudah perturbasi.
- **Subsurf (GEO-02):** Blender L2=98 vert, L3=386 vert quad-preserved, dan level dapat dinaikkan sampai 6 (renderLevels terpisah) `[terukur s.d. L3]`. Aetheria stack meng-clamp ke 3 dan kernel ke 4, crease bukan atribut per-edge.
- **Icosphere (GEO-09):** Blender subdiv 1–3 = 12/42/162 vert tri-seragam. Aetheria memetakan nama yang sama ke UV sphere 12×8 (`create.rs:94`) — topologi pole berbeda secara konstruksi.

### A.3 Census & grep perintah penting `[terukur]`

```text
Blender: MOD_*.cc=94 | MOD_grease_pencil_*.cc=26 | FX_shader_*.cc=10 | shader nodes=100 file (106 register) | geometry nodes=288 file
Blender: rg -i -w "retarget|mocap" source/ = 0 hit
Blender: git rev-parse HEAD (tag v5.3.1) = 6dba84d904e6d8ed72ba6c96396bd0417bf821b5
Aetheria: 970 berkas .rs terhitung (skrip Python, tanpa target/) — INT-01
Aetheria: 1782 #[test] ter-parse, 2 vakum — INT-06 | assert!(true) repo-wide = 0
Aetheria: thread_rng=0, seed-waktu=0, par_iter()=0 di core/**/*.rs — INT-07
Aetheria: grep loudnorm repo = 8 hit (0 di scene-core) — AUD-01 | LUFS di core/audio = 113 hit klaim, 0 implementasi BS.1770 — AUD-02
Aetheria: pengetahuan dimensi: geometry 296 file/138.488 LOC/778 test-attr; scene-core 79/56.301/256; rigging 95/38.464/124; motion 60/29.849/121; conditioning 79/26.986/45; material 37/21.292/50; render-cpu 59/23.636/62; render-gpu 36/12.907/56; llm-runtime 189/50.218/229
```

## Lampiran B. Daftar "tidak terverifikasi"

Semua klaim berikut **tidak** dijadikan bukti di laporan ini:

1. Seluruh path Blender di luar sparse set §2.2: `source/blender/gpu/` (kompiler material GPU), config OCIO `release/datafiles/colormanagement`, `editors/space_sequencer` (strip VSE, ducking Blender), `editors/space_clip` + libmv (tracking/solve), `editors/object` (operator bake Cycles), `blenloader`, solver cloth implisit `source/blender/sim/`, Mantaflow `extern/mantaflow`, solver IK internal `ikplugin/` (iTaSC/BIK), `animrig/intern/visualkey.cc`, importer BVH (`io/bvh`), glTF Blender (`io/gltf2`), Rigify (skrip di luar sparse), FBX *export*.
2. Angka gate test di semua `LAPORAN-STATUS-PARITAS-*.md` (sub-audit read-only; satu-satunya eksekusi audit adalah `cargo check` scratch — Lampiran A).
3. Perilaku runtime bake/render/TTS end-to-end dengan aset uji, dan perbandingan piksel (PSNR/SSIM). Probe headless Blender **sudah dilakukan** (Lampiran A.2: subsurf/icosphere/boolean terukur di sisi Blender); sisi Aetheria pada input yang sama **tidak dieksekusi** — perbandingannya adalah kode `[dibaca]` (clamp level, mapping primitif, perturbasi boolean), bukan angka runtime Aetheria.
4. Persentase paritas lama `LAPORAN-STATUS-PARITAS.md:15` (81,2% / 85% / 47,1% / 76,7%) — dokumen sumber GEOMETRY yang dirujuk tidak ada di repo.
5. Pin Blender lama dokumen paritas (`065ab41f…` main) vs pin audit ini (`6dba84d9…` v5.3.1): perbedaan perilaku antar-pin tidak ditelusuri per fitur; census ulang membuktikan tidak ada file GP baru di antara keduanya.

**Di luar alur fokus (satu baris, sesuai batas):** UI Studio (panel GP tetap state lokal — sudah tercatat sebagai temuan GP sebelumnya), kosmetik, dan tool LLM selain audio/GP tidak diaudit mendalam di sini.
