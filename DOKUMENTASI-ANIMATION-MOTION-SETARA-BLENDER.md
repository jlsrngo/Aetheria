# Kebutuhan Animation & Motion Engine (Dope Sheet, Graph Editor, NLA) Setara Blender — Daftar Kerja Lengkap (0-Gap Audit Section 4)

- **Tanggal:** 11 Desember 2026
- **Acuan audit:** perbandingan langsung kode Blender `github.com/blender/blender` @ `065ab41fcccc5451775000235a745af0d48f4cb2` (HEAD `main`, 11 Des 2026) vs Aetheria HEAD `0904518`.
- **Ruang lingkup & prinsip arsitektur headless LLM:** Section 4 (**Animation & Motion Editor**: Dope Sheet, Graph Editor, NLA). Sesuai arsitektur Aetheria (*headless* + LLM via `UniversalMotionDoc` dan `core/motion`), **fokus utama 0-gap adalah Engine Kernel & Kontrak Data LLM** — agar LLM dapat mendeskripsikan kurva gerakan alami (F-Curve), pengulangan/penggabungan klip (NLA), serta penataan timing/overlap (Dope Sheet) secara ringkas tanpa membengkakkan token keyframe frame-demi-frame. UI visual di Studio (`apps/`) bertindak sebagai lapisan tipis *inspector & fine-tuning* (`[C]`), bukan pengganda mesin animasi.
- **Sifat dokumen:** daftar kebutuhan & sensus gap penuh tanpa pemangkasan (bukan laporan status selesai). Setiap klaim di bawah ini **terbukti dari pembacaan kode langsung kedua sisi**.

---

## 0. Definisi "setara" yang dipakai dokumen ini

| Tingkat | Arti | Target |
|---|---|---|
| **A. Hasil akhir & ekspresivitas LLM setara** | Untuk Action, F-Curve (handle, easing, modifier, extrapolation), NLA track/strip/transition/timewarp, retiming, dan driver yang sama, hasil pose/transform per frame di `UnifiedScene` identik dengan Blender; LLM mampu mengekspresikannya secara deklaratif & hemat token | Wajib untuk semua item di dokumen ini |
| **B. Algoritma setara** | Kelas algoritma sama (mis. solver Bézier kubik 2D `correct_bezpart` + pencarian akar kurva waktu→nilai, evaluasi NLA 5-blend dengan quaternion combine/strip-time/transition, Euler discontinuity filter, Ramer-Douglas-Peucker/least-squares curve simplify, Gaussian smooth) | Dikejar untuk item yang ditandai `[B]` |
| **C. Workflow interaktif UI setara** | Antarmuka Dope Sheet / Graph Editor / NLA di Studio untuk menginspeksi & menyempurnakan animasi hasil LLM | Ringan/opsional sesuai kebutuhan Aetheria; **wajib** tipis tanpa logika evaluator duplikat di React TS (`docs/STUDIO.md` §3) |

### Baseline audit: apa yang sudah ada di Aetheria (dan kondisi kabelnya)

Audit langsung terhadap `core/motion`, `core/scene-core/src/unified_scene/`, `grammar/aetheria_motion.gbnf`, dan `apps/src/components/studio/timeline/` menemukan **tiga pulau implementasi yang sudah setengah jadi tetapi terputus satu sama lain**:

1. **Fondasi Engine di `core/motion` sudah ada sebagian besar konsep intinya, namun belum tersambung ke pipeline utama scene:**
   - [`interpolation.rs`](file:///e:/JS/Aetheria/core/motion/src/core/timeline/interpolation.rs): sudah memiliki `ScalarKeyframe` (`t`, `value`, `ease`, `bezier: Option<[f32; 4]>`), `ExtrapolationMode` (`Constant`, `Linear`, `Cycle`, `CycleWithOffset`, `Bounce`), `FcurveSpec`, `8` varian `FcurveModifier` (`Generator`, `FnGenerator`, `Envelope`, `Cycles`, `Noise`, `Limits`, `Stepped`, `Smooth`), `retime_monotonic_time`, dan `slerp_shortest_path`.
   - [`overlay.rs`](file:///e:/JS/Aetheria/core/motion/src/core/timeline/overlay.rs): sudah memiliki `LayerStage` (7 tahap: `Base`, `Locomotion`, `Action`, `Overlay`, `Ik`, `Manual`, `SecondarySpring`), `BlendMode` (`Override`, `Additive`), `MotionLayer`, `NlaMotionClip` (dengan smoothstep `blend_in_s`/`blend_out_s`), `evaluate_nla_timeline`, `evaluate_character_layer_stack`, dan `extract_root_motion`.
   - [`driver_eval.rs`](file:///e:/JS/Aetheria/core/motion/src/core/timeline/driver_eval.rs): sudah memiliki `DriverSpec` (`Sum`, `Average`, `Min`, `Max`, `Scripted` dengan RPN sandbox parser yang diuji unit).
   - **Temuan kabel terputus:** Pencarian simbol `FcurveSpec`, `NlaMotionClip`, `evaluate_nla_timeline`, dan `DriverSpec` di seluruh `core/scene-core/src` dan `core/studio-host/src` menghasilkan **0 kecocokan**. `UniversalMotionDoc` ([`contract.rs`](file:///e:/JS/Aetheria/core/motion/src/core/ir/contract.rs)) dan [`aetheria_motion.gbnf`](file:///e:/JS/Aetheria/grammar/aetheria_motion.gbnf) (16 op: `move`..`constrain`) belum membawa struktur `Action`, `FcurveSpec`, `NlaTrack`/`NlaStrip`, maupun `DriverSpec`, sementara `UnifiedScene` (`animation.rs`) bahkan untuk `material_keyframes` masih melakukan lerp linear polos.
2. **UI Dope Sheet / Graph Editor / NLA / Drivers di `apps/` sudah ada secara lokal di TypeScript — melanggar aturan arsitektur `STUDIO.md`:**
   - [`MotionEditorSuite.tsx`](file:///e:/JS/Aetheria/apps/src/components/studio/timeline/MotionEditorSuite.tsx) + [`motionCurveMath.ts`](file:///e:/JS/Aetheria/apps/src/components/studio/timeline/motionCurveMath.ts) sudah menyediakan tab `tracks`, `dope`, `graph`, `nla`, dan `drivers` dengan tipe `FcurveChannel`, `NlaStrip`, `PropertyDriver`, dan `FcurveModifierSpec`.
   - **Temuan audit:** selaras `0` kecocokan `fcurveChannels`/`nlaStrips` di Rust, modul frontend ini mengevaluasi F-Curve, Bézier handles, dan NLA **secara lokal di JavaScript** di atas `VideoComposition.props`, sama sekali tidak terhubung ke `core/motion` maupun `UnifiedScene` 3D (secara eksplisit bertentangan dengan [`docs/STUDIO.md`](docs/STUDIO.md) §3 & [`docs/MOTION.md`](docs/MOTION.md) §4). Bahkan `motionCurveMath.ts` justru sudah punya 2D `handleLeft`/`handleRight` per keyframe yang di struct Rust `ScalarKeyframe` malah belum ada!
3. **Gap Algoritma & Fitur terhadap Blender `065ab41f`:**
   - Belum ada `Action` asset reusable + *Slotted Actions* (`ActionSlot`), belum ada 2D `(frame, value)` Bézier handles (`Free`/`Aligned`/`Vector`/`Auto`/`AutoClamped`) dengan `correct_bezpart` di Rust, belum ada `NlaStrip` `Repeat`/`Time Scale`/`Strip Time F-Curve`/`Reverse`/`Transition`/`Meta`/`5 Blend Modes`/`3 Extend Modes`, belum ada `Euler Discontinuity Filter`, `Simplify/Decimate F-Curve`, `Sound-to-Samples` audio sync, `KeyframeType`, maupun operator **Dope Sheet** (`Overlap/Stagger`, batch retime, markers).

---

## 4A. Kernel Matematika yang Diambil dari Blender — Arsitektur Tetap Milik Aetheria

Sesuai [`docs/MOTION.md`](docs/MOTION.md) dan [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), seluruh matematika kurva, NLA, timing, dan driver berada terpusat di **`core/motion` (`core/timeline/`)** serta terekspose bersih ke `UniversalMotionDoc`, `RigSystem` (`core/rigging`), `UnifiedScene` (`core/scene-core`), dan LLM tool (`core/llm-runtime`).

### Aturan main (berlaku untuk semua kernel di bawah)

1. **Sumber kebenaran rumus = kode Blender pada pin `065ab41f`** (`DNA_anim_types.h`, `DNA_anim_enums.h`, `DNA_action_types.h`, `blenkernel/intern/{fcurve,nla}.cc`, `animrig/intern/{action,fcurve,evaluation,nla}.cc`, `editors/space_{graph,nla,action}/*`).
2. **Satu otoritas tunggal di `core/motion` (`f32`/`f64` Rust deterministik).** Hapus seluruh duplikasi evaluator kurva/NLA di React TS (`motionCurveMath.ts`); frontend hanya menampilkan titik/kurva hasil sampling `core/motion` dan mengirim mutasi JSON/IR ke backend.
3. **100% ramah LLM headless (`UniversalMotionDoc` + `aetheria_motion.gbnf`).** Setiap kurva, klip NLA berulang, dan aturan timing harus dapat dinyatakan ringkas (mis. klip aksi bernama + jumlah repeat + offset + blend mode + preset easing/modifier) tanpa memaksa LLM menulis ratusan angka keyframe.
4. **Kompatibel penuh ke belakang dengan `UniversalMotionDoc` v1.** Dokumen lawas yang hanya memakai `timeline` + `ease` string atau `bezier: [f32; 4]` tetap valid dan otomatis dikompilasi oleh `motion_ir`.
5. **Domain-agnostik (*universal channel targeting*).** Action, F-Curve, NLA, dan Driver tidak hanya menggerakkan `Bone` dan `Object Transform`, melainkan juga **Shape Key weights, Parameter Material (`roughness`/`metallic`/`emissive`), Fokus/FOV Kamera, Intensitas/Warna Lampu, Properti Modifier/GeoNodes, dan Grease Pencil Layer/FX**.
6. **Bukti penyetaraan = oracle numerik & uji integrasi `UnifiedScene`.** Setiap evaluator (`correct_bezpart`, 12 easing Blender, 8 F-Modifier + range/influence, NLA 5-blend + `strip_time` + quaternion combine, Euler filter) wajib punya unit test terhadap nilai referensi Blender dan uji round-trip via `UniversalMotionDoc` → `UnifiedScene::evaluate_at()`.

### Kernel yang diambil (Section 4 — Lengkap K-MOT1 s/d K-MOT14)

| # | Kernel (asal Blender @ `065ab41f`) | Yang diambil | Kondisi Aetheria kini | Owner |
|---|---|---|---|---|
| K-MOT1 | **Action, Action Group & Slotted Action Datablock** — `DNA_action_types.h` (`bAction`, `ActionLayer`, `ActionStrip`, `ActionSlot`, `ActionChannelbag`, `bActionGroup`), `animrig/intern/action.cc` | Datablock `ActionClip` reusable berisi `ActionGroup` (mis. `Torso`, `Arm.L`, `Facial`, `Camera`), peta channel target (`TargetPath`: bone/mesh/material/shapekey/camera/light/prop), **Slotted Binding** (1 Action dapat memegang beberapa slot paralel untuk interaksi 2 karakter atau aktor+kamera sekaligus), serta durasi/range asli (`frame_start..frame_end`) | Tidak ada datablock Action reusable ber-slot; `UniversalMotionDoc` menyisipkan array datar `timeline` & `channels` satu kali pakai per dokumen | `core/motion` (`core/ir/` + `core/timeline/`) + `core/scene-core` |
| K-MOT2 | **AnimData Per-Entitas / Per-Scene & Evaluation Context** — `DNA_anim_types.h` (`AnimData`), `animrig/intern/evaluation.cc` | Struktur evaluasi tunggal per pemilik (`AnimData`: `active_action` + `slot`, `nla_tracks`, `drivers`, `overrides`), urutan evaluasi Blender **Drivers + Active Action / NLA Stack** serta dukungan *AnimOverride* (perubahan viewport belum di-keyframe tidak hilang sebelum scrub) | Evaluasi terpecah: `SimulationWorld` untuk `MotionIrProgram`, `bone_keyframes` & `material_keyframes` di `UnifiedScene`, dan `ShapeKeyBank` terpisah tanpa `AnimData` terpadu | `core/motion` + `core/scene-core` |
| K-MOT3 | **Graph Editor I: Full 2D Bézier Handles, Anti-Loop & 12+ Easing Blender** — `blen_fcurve.cc` (`fcurve_eval_keyframes`, `BKE_fcurve_correct_bezpart`, `findzero`, `berekeny`), `DNA_anim_enums.h` (`eFCurve_Smoothing`) | `Keyframe2D` penuh dengan koordinat waktu+nilai untuk 3 titik (`handle_left: [f32; 2]`, `pt: [f32; 2]`, `handle_right: [f32; 2]`), 5 mode handle (`Free`, `Aligned`, `Vector`, `Auto`, `AutoClamped` + `CONT_ACCEL` smoothing kontinyu), **solver Bézier anti-looping `correct_bezpart` + root-finder waktu→nilai**, serta seluruh 12+ tipe interpolasi Blender (`Constant`, `Linear`, `Bezier`, `Back`, `Bounce`, `Circ`, `Cubic`, `Elastic` + amp/period, `Expo`, `Quad`, `Quart`, `Quint`, `Sine` × `In`/`Out`/`InOut`/`Auto`) | Rust `ScalarKeyframe` hanya punya `bezier: Option<[f32; 4]>` 1D (tanpa `handleLeft`/`handleRight` 2D dan tanpa `correct_bezpart`), sementara `handleLeft`/`handleRight` 2D malah hanya ada di TS (`motionCurveMath.ts`)! | `core/motion` (`timeline/interpolation.rs`) |
| K-MOT4 | **Graph Editor II: Extrapolation & F-Curve Modifiers Lengkap dengan Frame Range + Influence** — `DNA_anim_types.h` (`FModifier`, `FMod_*`), `blen_fcurve.cc` (`evaluate_fcurve_modifiers`, `fcurve_eval_samples`) | Tingkatkan 8 `FcurveModifier` yang sudah ada di Rust (`Generator`, `FnGenerator`, `Envelope`, `Cycles`, `Noise`, `Limits`, `Stepped`, `Smooth`) agar mendukung **`restrict frame range` (`sfra`, `efra`, `blend_in`, `blend_out`)**, **`influence`**, `mute`, **`additive` flag pada `FnGenerator`**, **`FMod_Envelope` (`midval`, `min/max` interval Blender sejati)**, mode kombinasi `Noise` (`Replace`/`Add`/`Subtract`/`Multiply`, `roughness`, `lacunarity`), Gaussian smoothing (`sigma`, `filter_width`), **`FPoint` dense sample array**, serta eksekusi modifier berurutan | `interpolation.rs` (baris 616–685) menjalankan `Smooth`/`Stepped`/`Cycles` di luar loop urutan tumpukan, belum punya `sfra..efra`/`influence`, mengabaikan `additive` di `FnGenerator`, memakai multiplier `Envelope` sederhana, dan belum punya `FPoint` maupun koneksi ke `UnifiedScene` | `core/motion` + `core/scene-core` |
| K-MOT5 | **Graph Editor III: Euler Filter, Curve Simplify/Decimate, Bake & Sample Conversion** — `editors/space_graph/graph_edit.cc`, `blen_fcurve.cc` (`Keys to Samples` ↔ `Samples to Keys`) | **`euler_discontinuity_filter`** (hilangkan lonjakan `±360°` gimbal pada kurva Euler XYZ/YXZ dll. pasca-retarget/physics bake), **`simplify_fcurve(tolerance)`** (konversi kurva mocap/simulasi rapat `FPoint` menjadi keyframe Bézier ringkas untuk LLM!), `clean_keyframes`, `smooth_keys`, `equalize_handles`, `mirror_keys` (waktu/nilai), serta **`bake_samples` / `keys_to_samples`** (`FPoint` dense cache) | **Tidak ada** (`hygiene.rs` di `core/rigging` baru punya `repair_quat_hemisphere` untuk kuaternion, belum ada Euler filter atau Curve Simplify/Bake pada `core/motion`) | `core/motion` |
| K-MOT6 | **Dope Sheet Engine: Keyframe Types, Cycle-Aware Seam, Keying Sets, Overlap & Markers** — `DNA_action_types.h` (`TimeMarker`), `DNA_anim_types.h` (`KeyingSet`), `DNA_anim_enums.h` (`INSERTKEY_CYCLE_AWARE`), `editors/animation/{anim_markers,keyframes_edit}.cc` | 6 tipe semantik keyframe (`Keyframe`, `Breakdown`, `Extreme`, `Jitter`, `MovingHold`, `Generated`), **Cycle-Aware Keyframing** (ikat ujung↔pangkal loop agar siklus berjalan bebas patah/lompat), **Keying Sets** standar (`Loc`, `Rot`, `Scale`, `LocRotScale`, `Available`, `WholeCharacter`), **Timeline & Pose Markers** (sinkron `.words.json`), operator timing batch (`offset_keys`, `scale_time_range`, **`stagger_overlap(chain, delay_frames)`**), serta **`sound_to_fcurve`** | Tidak ada `KeyframeType`, `Cycle-Aware`, `KeyingSets`, `Markers`, maupun operator `stagger_overlap` / `sound_to_fcurve`; `retime_monotonic_time` belum dihubungkan ke `Dope Sheet` / `Action` tracks | `core/motion` + `core/audio` + `core/scene-core` |
| K-MOT7 | **NLA Engine Penuh: Track Stack, 5 Blend Modes, 3 Extend Modes & Quaternion Combine** — `DNA_anim_types.h` (`NlaTrack`, `NlaStrip`), `DNA_anim_enums.h` (`eNlaStrip_Blend_Mode`, `eNlaStrip_Extrapolate_Mode`), `blen_nla.cc` (`nlastrip_evaluate`) | `NlaTrack` bertingkat (`muted`, `solo`, `protected`, urutan stack bawah→atas) + `NlaStrip` dengan: **5 mode blend Blender** (`Replace`, `Add`, `Subtract`, `Multiply`, `Combine` — membedakan transform `loc` additive, `rot` kuaternion perkalian berurut / Euler combine, dan `scale` multiplikatif!), **3 mode ekstrapolasi** (`Hold`, `HoldForward`, `Nothing`), trim `action_start..action_end`, **`repeat: f32`**, **`scale: f32`** (speed factor), `reverse`, dan `bone_mask`/`channel_mask` selektif (mis. track atas hanya menimpa tangan kanan & wajah di atas siklus jalan) | `overlay.rs` (`NlaMotionClip` & `evaluate_nla_timeline`) baru mendukung 2 `BlendMode` (`Override`, `Additive`), tanpa `NlaTrack`, tanpa `Subtract`/`Multiply`/`Combine` sejati, tanpa `Hold`/`HoldForward`/`Nothing`, tanpa `repeat`/`scale`/`reverse` strip langsung, **dan terisolasi dari `UnifiedScene`** | `core/motion` (`timeline/overlay.rs`) + `core/scene-core` |
| K-MOT8 | **NLA Engine II: Transitions, Meta-Strips, Animated Strip Time/Influence & Tweak Mode** — `DNA_anim_types.h`, `blen_nla.cc`, `editors/space_nla/nla_edit.cc` | **`Transition Strip`** otomatis (crossfade halus antara ujung strip A dan awal strip B termasuk antar pose berbeda), **`Meta-Strip`** (menggabung beberapa strip menjadi 1 blok untuk dipindah/skala/repeat serentak), **Local Strip F-Curves** untuk **`animated_influence`** & **`animated_strip_time`** (mengontrol perlambatan/diam/mundur *time-remapping* klip secara dinamis via kurva!), **Strip-level `FcurveModifier`**, **NLA `Bake Down` / Flatten** ke satu Action bersih untuk export `.glb`, serta **Tweak Mode** non-destruktif | **Tidak ada** (`NlaMotionClip` baru memakai `blend_in_s`/`blend_out_s` polinomial tetap) | `core/motion` + `core/scene-core` |
| K-MOT9 | **Drivers Engine Terpadu (`AnimData.drivers` ↔ `RigSystem` ↔ `ShapeKeys` ↔ `Material`)** — `core/motion/src/core/timeline/driver_eval.rs`, `DNA_anim_types.h` (`ChannelDriver`, `DriverTarget`), `animrig/intern/driver.cc` | Menyatukan `DriverSpec` (`core/motion`) agar dapat membaca target lintas subsistem (`Transform Channel` di ruang World/Local/Custom, `Rotational Difference`, `Distance`, `Single Property` bone/shapekey/material/scene) serta menulis keluaran ke properti target mana pun lewat ekspresi RPN sandboxed + *F-Curve modifier/ramp* | `driver_eval.rs` (`Sum`/`Average`/`Min`/`Max`/`Scripted`) sudah teruji unit, tetapi **tidak terhubung ke `UnifiedScene`**, sedangkan `RigConstraint::Driver` di `core/rigging` hanya melakukan `ctrl * mul + offset` sederhana | `core/motion` + `core/rigging` + `core/scene-core` |
| K-MOT10 | **Camera Animation, Cut Tracks & Look-At/Path Rigging Timeline** — `core/scene-core`, `core/motion`, `UniversalCamera` | Memastikan `Action`/F-Curve/NLA dapat menganimasikan posisi/rotasi kamera, **focal length (FOV), DoF focus distance / aperture, camera shake (`Noise` FModifier), Follow Path + `retime` kecepatan pada kurva Bézier 3D**, serta **Camera Marker Bind / Cut Sequencer** deterministik antar beberapa kamera | `UniversalCamera` hanya mendukung mode gerak sederhana tanpa F-Curve FOV/DoF, tanpa camera-cut binding di Dope Sheet markers, dan tanpa NLA layering kamera | `core/motion` + `core/scene-core` |
| K-MOT11 | **Animasi Properti Shader, Light, Modifier & Grease Pencil via F-Curve** — `core/scene-core/src/unified_scene/animation.rs` & `evaluation.rs` | Memindahkan `material_keyframes` (saat ini lerp linear polos) dan animasi properti Lampu (energi/warna/sudut), Shape Key `curval` / `eval_time`, Parameter Modifier (`Build`, `Noise`, `Mask`), dan Grease Pencil `opacity`/FX ke jalur evaluasi **`FcurveSpec` + `AnimData`** | `sample_material_param` (`animation.rs`) hanya linear lerp `BTreeMap` mentah tanpa easing/modifier; animasi lampu/modifier/GP via F-Curve belum ada | `core/motion` + `core/scene-core` |
| K-MOT12 | **Handshaking Timeline ↔ Simulasi Fisika (`JoltPhysics`, `XPBD` & Cache/Bake)** — `core/motion/src/core/{timeline/world,sim/pointcache}.rs` | Memadukan animasi kinematik (Action/F-Curve/NLA) dengan fisika: toggle **`Animated / Kinematic ↔ Dynamic Ragdoll`** ber-keyframe di frame tertentu, **Motion Blur / Subframe Interpolation** saat evaluasi antar-frame (`evaluation_time` pecahan), dan **Bake Physics / Action → Clean F-Curves** (dengan `Simplify` opsional) agar LLM/user dapat mengedit atau mengekspor hasil simulasi ke `.glb` | `SimulationWorld` sudah menjalankan Jolt + XPBD, tetapi transisi *kinematic-to-ragdoll* per keyframe, subframe motion sampling, dan *Bake Sim → FCurve/Action* untuk ekspor/edit masih terbatas | `core/motion` + `core/scene-core` |
| K-MOT13 | **Kontrak LLM `UniversalMotionDoc` v2 & `aetheria_motion.gbnf` Lengkap** — `core/motion/src/core/ir/contract.rs`, `grammar/aetheria_motion.gbnf`, `core/llm-runtime/src/tool/universal_motion_tool.rs` | Perluas `UniversalMotionDoc` (kompatibel 100% v1!) untuk membawa: `actions` (koleksi `ActionClip` reusable bernama + slot), `tracks` NLA (`repeat`, `scale`, `blendMode`, `extendMode`, `blendIn/Out`, `reverse`, `stripTimeCurve`, `transitions`), `fcurves` (handle, interpolation, easing, extrapolation, 8 modifiers dgn range), `drivers` (`DriverSpec`), `markers` (sinkron audio `.words.json`), dan op baru di `aetheria_motion.gbnf` (`action`, `nla_strip`, `transition`, `fcurve`, `modifier`, `marker`, `stagger`, `bake_action`) | `UniversalMotionDoc` baru punya `actors`/`objects`/`cameras`/`timeline`/`channels`; `aetheria_motion.gbnf` hanya punya 16 op sederhana tanpa NLA/FCurve/Action/Marker/Driver | `core/motion` + `core/llm-runtime` |
| K-MOT14 | **Penyatuan Studio Timeline UI tipis (`MotionEditorSuite.tsx`) & Penghapusan Duplikasi TS** — `apps/src/components/studio/timeline/{Timeline,MotionEditorSuite,motionCurveMath}.*`, `core/studio-host/src/studio/` | **Hapus** evaluator duplikat F-Curve/NLA/Driver di `motionCurveMath.ts`; jadikan `MotionEditorSuite.tsx` (Dope Sheet, Graph Editor, NLA, Drivers) terhubung langsung via endpoint `core/studio-host` ke `UnifiedScene` (`core/motion`), menampilkan kurva sampel presisi dari Rust sehingga hasil render final 100% identik dengan pratinjau timeline Studio | `MotionEditorSuite.tsx` saat ini terputus dari `UnifiedScene`/`core/motion`, hanya membaca/mengubah `VideoComposition.props` di memori React lewat `motionCurveMath.ts` | `apps/` + `core/studio-host` |

### Yang sengaja TIDAK diambil (substrat & UX yang disederhanakan untuk workflow LLM headless)

- **Tidak meniru UI kompleksitas penuh editor desktop Blender (`space_graph`/`space_nla`/`space_action`):** Aetheria tidak membutuhkan lusinan *pie menu*, *channel filtering heuristics* (`anim_filter_*.cc` ratusan rule C), *Drivers Editor UI kompleks*, atau toolbar desktop penuh untuk menyaingi Blender secara interaksi mouse — Studio UI cukup berupa *inspector & visual tweaker* tipis atas data `core/motion` (`K-MOT14`).
- **Struktur C++ Blender `FCurve *bezt`, `ListBase`, `bActionStrip`, `RNA_path_resolve_property`:** Aetheria tetap menggunakan struct Rust murni (`ActionClip`, `FcurveSpec`, `NlaTrack`, `NlaStrip`, `DriverSpec`) dan alamat path target deterministik Aetheria (`"entity:hand_ik.L/loc.x"`, `"rig:char_1/shapekey:jawOpen"`, `"mat:cloth/roughness"`).
- **Eksekusi Python pada Driver:** tetap memakai [`evaluate_driver_expression`](file:///e:/JS/Aetheria/core/motion/src/core/timeline/driver_eval.rs#L237) sandboxed Rust yang sudah ada di Aetheria (bukan Python `eval()`).

---

## 4B. Sensus Sub-Katalog Blender Animation/Motion vs Aetheria

### 1. Sensus Action, Channels, & Keyframe Semantics (`DNA_action_types.h`, `DNA_anim_enums.h`)

| Fitur Blender (`065ab41f`) | Detail Blender | Status Aetheria (`0904518`) |
|---|---|---|
| **Reusable Action & Multi-Slot Binding** | `bAction` terpisah dari objek + `ActionSlot` (beberapa objek/karakter berbagi 1 Action terkoordinasi) + `ActionChannelbag` + `bActionGroup` | **Tidak ada** (`UniversalMotionDoc` menempelkan `timeline`/`channels` langsung per dokumen; tidak ada slot/group reusable) |
| **Keyframe Types** | 6 tipe: `Keyframe`, `Breakdown`, `Extreme`, `Jitter`, `MovingHold`, `Generated` (metadata semantik untuk retiming/onion-skin/breakdown) | **Tidak ada** di `ScalarKeyframe` (`interpolation.rs`) maupun `UniversalTimelineItem` (`contract.rs`) |
| **Timeline & Pose Markers** | `TimeMarker` pada Scene & Action (termasuk ikatan kamera `camera` per marker & pose markers) | **Tidak ada** di `core/motion` (audio `.words.json` terpisah di `core/audio` & belum menjadi Timeline Marker resmi) |

### 2. Sensus Graph Editor & F-Curve Engine (`blen_fcurve.cc`, `DNA_anim_types.h`)

| Fitur Blender (`065ab41f`) | Detail Blender | Status Aetheria (`0904518`) |
|---|---|---|
| **Interpolasi & Easing** | `Constant`, `Linear`, `Bezier` + 10 Penner easing (`Back`, `Bounce`, `Circ`, `Cubic`, `Elastic` + amp/period, `Expo`, `Quad`, `Quart`, `Quint`, `Sine`) × (`Auto`, `EaseIn`, `EaseOut`, `EaseInOut`) | Ada di `interpolation.rs` (subset ease string), **belum** terpakai oleh `UniversalMotionDoc`/`UnifiedScene` dan **belum** punya full parameter `Back.back` & `Elastic.(amplitude, period)` per keyframe |
| **2D Bézier Handles & Anti-Looping** | `vec[0..3]` (2D frame+value kiri/titik/kanan), 5 handle type (`Free`, `Aligned`, `Vector`, `Auto`, `AutoClamped`), `FCURVE_SMOOTH_CONT_ACCEL`, `BKE_fcurve_correct_bezpart` | Rust `ScalarKeyframe` **belum punya** 2D `handleLeft`/`handleRight` maupun `correct_bezpart` (malah baru ada di JS `motionCurveMath.ts` yang terisolasi!) |
| **Extrapolation & Dense Cache** | `Constant`, `Linear` + `FModifier Cycles` + `FPoint` dense sample evaluation (`fcurve_eval_samples`) | Sudah ada 5 `ExtrapolationMode` (`interpolation.rs`), **belum ada** `FPoint` dense cache maupun koneksi ke `UnifiedScene` |
| **8 F-Curve Modifiers** | `Generator`, `FnGenerator` (+ `additive`), `Envelope` (`midval`, `min/max`), `Cycles`, `Noise` (+ roughness/lacunarity/blend mode), `Limits`, `Stepped`, `Smooth` (Gaussian) — **berurutan di stack dengan `influence` & range `sfra..efra` + `blendin/blendout`** | Ada 8 enum dasar di `interpolation.rs`, namun `Envelope` hanya multiplier sederhana, `FnGenerator` mengabaikan `additive`, `Smooth`/`Stepped`/`Cycles` di luar urutan stack, kurang `influence`/`sfra..efra`, dan **terputus** dari `UnifiedScene` |
| **Curve Utility Ops** | `Euler Discontinuity Filter`, `Simplify/Clean`, `Keys ↔ Samples`, `Smooth Keys`, `Sound to Samples`, `Bake Keyframes`, `Equalize Handles`, `Mirror` | Baru ada `retime_monotonic_time` & `normalize_keyframes`; **belum ada** Euler filter, Simplify F-Curve, Sound-to-Samples, maupun Bake |

### 3. Sensus NLA Engine (`DNA_anim_types.h`, `blen_nla.cc`)

| Fitur Blender (`065ab41f`) | Detail Blender | Status Aetheria (`0904518`) |
|---|---|---|
| **Hirarki Track & Strip** | Multi `NlaTrack` (`Muted`, `Solo`, `Protected`), strip `Clip`, **`Transition`**, **`Meta`**, `Sound` | [`overlay.rs`](file:///e:/JS/Aetheria/core/motion/src/core/timeline/overlay.rs) baru punya daftar datar `NlaMotionClip` (hanya untuk unit test/runtime terisolasi); UI TS `nlaStrips` terputus |
| **Blending & Extrapolation** | 5 Blend Mode (`Replace`, `Add`, `Subtract`, `Multiply`, `Combine`) + 3 Extend Mode (`Hold`, `HoldForward`, `Nothing`) | Baru 2 Blend Mode (`Override`, `Additive`) di `overlay.rs`, tanpa `Subtract`/`Multiply`/`Combine` dan tanpa 3 `ExtendMode` |
| **Timing & Remapping** | `repeat`, `scale`, `actstart..actend` trim, `Auto Blends`, `Reverse`, plus F-Curve **`animated_influence` & `animated_strip_time`** + Strip `FModifiers` | Baru punya `start_s`, `duration_s`, `blend_in_s`, `blend_out_s`; **belum ada** `repeat`, `scale`, `actstart/actend`, `reverse`, `animated_strip_time`, `Transition`, maupun `Meta` |
| **Interaksi Scene & Bake** | Integrasi `AnimData` ke Scene Evaluation + NLA `Bake Down` / `Visual Bake` ke Action tunggal | **0 kecocokan** NLA di `core/scene-core` (`UnifiedScene`) |

---

## §1. Datablock Action, AnimData & Multi-Domain Binding (`core/motion` + `core/scene-core`)

### Gap terverifikasi
`UniversalMotionDoc` belum memiliki datablock `ActionClip` reusable maupun konsep `AnimData` per entitas; target evaluasi animasi di `UnifiedScene` masih terfragmentasi (`bone_keyframes`, `material_keyframes`, `SimulationWorld`, `ShapeKeyBank`).

### Kebutuhan lengkap
1. **Tambahkan `ActionClip` & `ActionSlot` ke `core/motion` (`core/ir/` / `core/timeline/action.rs`) [A]:**
   - Struktur: `id`, `name`, `frame_range: (f32, f32)`, `fps: f32`, `groups: Vec<ActionGroup>`, `slots: BTreeMap<String, ActionChannelBag>` (setiap channel memiliki `TargetPath` deterministik: `BoneLoc/Rot/Scale`, `EntityTransform`, `ShapeKey`, `MaterialParam`, `CameraParam`, `LightParam`, `RigControl`, `ModifierParam`), dan `markers: Vec<ActionMarker>`.
   - Satu `ActionClip` bisa dipakai ulang berkali-kali di berbagai rentang waktu NLA atau dipakai antar karakter berbeda yang memakai nama tulang/slot kompatibel.
2. **Standarisasi `AnimData` di `UnifiedScene` [A]:**
   - Setiap entitas/rig/kamera/lampu/material dapat merujuk `AnimData` terpadu (`active_action`, `slot_id`, `nla_tracks`, `drivers`) yang seluruhnya dievaluasi oleh `core/motion` pada `UnifiedScene::evaluate_at(time_s)` — menggantikan pembacaan ad-hoc terpisah (tetap mempertahankan API `add_material_keyframe` dll. sebagai *sugar* ke `AnimData`).
   - **Owner:** `core/motion/src/core/{ir,timeline}/`, `core/scene-core/src/unified_scene/`.
   - **Gate:** 1 `ActionClip` 2-slot menganimasikan 2 karakter bertarung secara serentak dari satu sumber Action tanpa duplikasi data dan ter-evaluasi deterministik di `UnifiedScene::evaluate_at()`.

---

## §2. Graph Editor Kernel Lengkap (F-Curve 2D Handles, Modifiers, Euler Filter & Simplify)

### Gap terverifikasi
`ScalarKeyframe` di Rust belum menyimpan 2D handle `(t, v)`, `correct_bezpart`, atau parameter penuh `Back`/`Elastic`; `FcurveModifier` kurang range `sfra..efra`, `influence`, dan mode blend noise; tidak ada Euler filter, curve simplify, maupun koneksi ke `UnifiedScene`/`UniversalMotionDoc`.

### Kebutuhan lengkap
1. **Upgrade `ScalarKeyframe` & Evaluator Bézier (`core/motion/src/core/timeline/interpolation.rs`) [A/B]:**
   - Tambahkan dukungan 2D Bézier Triple opsional pada `ScalarKeyframe`: `handle_left: Option<[f32; 2]>`, `handle_right: Option<[f32; 2]>`, `handle_type: HandleType` (`Free`, `Aligned`, `Vector`, `Auto`, `AutoClamped`), `interpolation: InterpMode` (`Constant`, `Linear`, `Bezier`, serta seluruh 10 Penner easing Blender dengan `easing_dir: Auto|In|Out|InOut` + `back_overshoot`, `elastic_amp`, `elastic_period`), dan `keyframe_type: KeyframeType` (`Keyframe`, `Breakdown`, `Extreme`, `Jitter`, `MovingHold`, `Generated`).
   - Implementasikan fungsi `recompute_auto_handles` (termasuk mode *Continuous Acceleration* `CONT_ACCEL`) dan `correct_bezpart` + root-solver waktu→nilai persis `blen_fcurve.cc` agar tidak ada kurva Bézier melipat/berputar balik saat handle digeser agresif [B].
2. **Lengkapi 8 `FcurveModifier` + Stack Urut + `FPoint` Samples [A/B]:**
   - Bungkus `FcurveModifier` dengan properti umum Blender `FModifier`: `enabled: bool`, `influence: f32`, `restrict_range: Option<(f32, f32)>`, `blend_in: f32`, `blend_out: f32`, dan jalankan evaluasi sesuai **urutan tumpukan (stack order)** pengguna.
   - Perbaiki [`interpolation.rs`](file:///e:/JS/Aetheria/core/motion/src/core/timeline/interpolation.rs#L654-L685) agar `FnGenerator` mendukung flag `additive: bool`, `Envelope` mengikuti model `(midval, min, max, min_dist, max_dist)` Blender (`FMod_Envelope`), `Noise` mendukung `modification: Replace|Add|Subtract|Multiply`, `roughness`, `lacunarity`, serta `Smooth` mendukung kernel Gaussian (`sigma`, `filter_width`).
   - Tambahkan representasi `FPoint` dense samples (`Samples`) pada `FcurveSpec` setara `fcurve_eval_samples` untuk hasil bake fisika/audio berfrekuensi tinggi.
3. **Utilitas Analisis & Pembersihan Kurva (`core/motion/src/core/timeline/curve_ops.rs`) [A/B]:**
   - **`euler_discontinuity_filter(rx, ry, rz)`:** deteksi & unwrapping lompatan `±2π` serta perbaikan *gimbal flip* antar axis Euler sepanjang timeline [B].
   - **`simplify_fcurve(samples, error_tol)` & `clean_keyframes(epsilon)`:** mereduksi kurva dense (`Samples` mocap/physics bake) menjadi keyframe Bézier minimal yang tetap dalam toleransi galat (sangat penting saat mengirim balik atau meringkas animasi ke/dari LLM!).
   - **`bake_fcurve_to_samples`** & **`sound_to_fcurve(audio_rms_or_spectrum)`** (membuat kurva sinkronisasi ritme suara/musik di `core/motion` dari hasil analisis `core/audio`).
   - **Owner:** `core/motion/src/core/timeline/interpolation.rs` + `curve_ops.rs`.
   - **Gate:** test paritas numerik `evaluate_fcurve` (2D Bézier `AutoClamped` + `correct_bezpart` + `Elastic` + `Cycles(Offset)` dengan `sfra..efra`) cocok `< 1e-4` dengan kurva oracle Blender; `euler_discontinuity_filter` menghilangkan `360°` spike 100% pada rotasi penuh `720°`; `simplify_fcurve` meringkas 300 sample mocap menjadi `<= 25` keyframe dengan max error `< 0.5°`.

---

## §3. NLA Engine Penuh (Tracks, 5 Blend Modes, Transitions, Timewarp & Bake)

### Gap terverifikasi
`overlay.rs` (`NlaMotionClip` & `evaluate_nla_timeline`) masih sederhana (2 blend mode, tanpa `NlaTrack`, tanpa `repeat`/`scale`/`reverse`, tanpa `Transition`, `Meta`, `animated_strip_time`) dan tidak pernah dipanggil oleh `UniversalMotionDoc` maupun `UnifiedScene`.

### Kebutuhan lengkap
1. **Model `NlaTrack` & `NlaStrip` Penuh (`core/motion/src/core/timeline/overlay.rs`) [A/B]:**
   - `NlaTrack`: `name`, `muted`, `solo`, `protected`, `strips: Vec<NlaStrip>` (stack bawah→atas: track bawah dievaluasi lebih dulu, track atas memodifikasi hasilnya).
   - `NlaStrip` tipe `Clip` / `Transition` / `Meta`:
     - Referensi `action_id` + `slot_id`, rentang timeline `[start_frame, end_frame]`, rentang isi aksi `[action_start, action_end]`, `repeat: f32`, `scale: f32`, `reverse: bool`, `blend_in: f32`, `blend_out: f32`, `auto_blend: bool`.
     - **5 Blend Mode (`NlaBlendMode`):** `Replace`, `Add`, `Subtract`, `Multiply`, **`Combine`** (menangani transform `pos` additive, `rot` quaternion/Euler komposisi benar, dan `scale` multiplikatif sekitar `1.0`!).
     - **3 Extrapolation Mode (`NlaExtendMode`):** `Hold`, `HoldForward`, `Nothing`.
     - **`animated_influence` & `animated_strip_time`:** F-Curve lokal pada strip untuk mengontrol *ease-in/out* pengaruh maupun *time-remapping* klip (mis. memperlambat ayunan pukulan menjadi *slow-motion* di tengah aksi!) plus strip-level `FcurveModifier`.
     - `bone_mask` / `channel_mask` untuk *partial-body layering* (mis. strip atas hanya menganimasikan kepala+lengan kanan di atas siklus jalan `Locomotion`).
2. **Transisi Otomatis, Meta-Strip & NLA Flatten/Bake [A]:**
   - `Transition` strip otomatis menginterpolasikan nilai akhir strip sebelumnya ke nilai awal strip sesudahnya (termasuk SLERP rotasi terpendek).
   - **`bake_nla_to_action`:** membakar seluruh stack `NlaTrack` menjadi satu `ActionClip` bersih ber-keyframe (wajib untuk export `.glb` standar ke engine eksternal).
   - **Owner:** `core/motion/src/core/timeline/overlay.rs` + `core/scene-core/src/unified_scene/`.
   - **Gate:** skenario test terintegrasi di `UnifiedScene`: `Track 1 (WalkCycle, repeat=4, Combine)` + `Track 2 (Transition -> Idle, Hold)` + `Track 3 (WaveHand, bone_mask=arm.R, Add)` mengevaluasi kaki tetap berjalan tanpa patah saat transisi dan lengan kanan melambai mulus; `bake_nla_to_action` menghasilkan selisih pose `< 1e-4` dari evaluasi NLA live.

---

## §4. Dope Sheet Engine & Timing Tools (Overlap, Markers, Retime & Audio Sync)

### Gap terverifikasi
Belum ada `KeyframeType`, `Markers`, operasi stagger/overlap hierarkis, maupun API retime terpusat yang mudah dipanggil oleh LLM atau UI Dope Sheet.

### Kebutuhan lengkap
1. **Operasi Timing Terprogram (`core/motion/src/core/timeline/dope_ops.rs`) [A]:**
   - `retime_range(target_filter, pivot_t, scale)` (percepat/perlambat fragmen gerakan secara serentak tanpa menggeser klip lain).
   - `shift_keys(target_filter, delta_t)` & `snap_keys_to_frame(fps)`.
   - **`stagger_hierarchy(bones_ordered, delay_per_level_s)`:** memberi offset waktu bertahap dari tulang pangkal ke ujung (leher→kepala, bahu→siku→pergelangan, pangkal ekor→ujung ekor) — cara instan bagi LLM menciptakan *overlap & follow-through* alami!
   - **`Cycle-Aware Keyframing` & `Keying Sets`:** mode `cycle_aware: bool` (mengunci nilai/handle keyframe pertama & terakhir siklus agar loop bebas patah) dan 6 `KeyingSet` bawaan (`Loc`, `Rot`, `Scale`, `LocRotScale`, `Available`, `WholeCharacter`) untuk mempermudah *auto-keying* & LLM action emission; plus penyambungan compiler [`character_actions.rs`](file:///e:/JS/Aetheria/core/motion/src/core/timeline/character_actions.rs) agar dapat memancarkan `ActionClip` + `NlaTrack` alih-alih hanya keyframe linier datar.
2. **Timeline & Action Markers Terikat Audio/Camera [A]:**
   - `TimelineMarker`: `time_s`, `name`, `marker_kind` (`Event`, `Beat`, `WordSync`, `CameraCut(cam_id)`, `PoseTag`), dapat dibangkitkan otomatis dari file `.words.json` hasil `core/audio` sehingga LLM dan Dope Sheet langsung tahu titik timing ucapan untuk mengunci ekspresi wajah/gerakan tangan/perpindahan kamera.
   - **Owner:** `core/motion/src/core/timeline/dope_ops.rs`, `core/audio/`, `core/scene-core/`.
   - **Gate:** uji `stagger_hierarchy` pada rantai ekor 5 tulang + uji sinkronisasi `WordSync` marker menembak event/viseme tepat pada timestamp `.words.json`.

---

## §5. Drivers Engine Terpadu & Sinkronisasi Lintas Subsistem

### Gap terverifikasi
`DriverSpec` (`core/motion/src/core/timeline/driver_eval.rs`) baru diuji unit mandiri dan belum disambungkan ke `UnifiedScene`, `RigSystem` (`core/rigging`), `ShapeKeyBank`, maupun `Material`.

### Kebutuhan lengkap
1. **Driver Binding Registry (`UnifiedDriver` di `core/motion` + `core/scene-core`) [A]:**
   - Hubungkan sumber variabel nyata scene ke `DriverSpec`:
     - `BoneTransform(bone_id, channel, space)`
     - `EntityTransform(entity_id, channel)`
     - `RotationalDifference(bone_a, bone_b)` & `Distance(target_a, target_b)`
     - `SingleProperty(path)` (mis. `rig:ctrl/IK_FK`, `scene:time_s`, `audio:rms`)
   - Evaluasi deterministik sebelum rendering per frame (memakai `evaluate_driver_expression` yang sudah ada + optional `FcurveSpec` remapping ramp) untuk menulis ke target **Shape Keys, Constraints/Rig properties, Material parameters (`emissive`/`roughness`), Lights, dan Cameras** (pengganti ekspresi Python Blender yang aman & 100% deterministik).
   - **Owner:** `core/motion/src/core/timeline/driver_eval.rs`, `core/scene-core/src/unified_scene/evaluation.rs`.
   - **Gate:** uji driver ekspresif di `UnifiedScene` (mis. `emissive` pedang = `clamp(distance(hand, target), 0, 1) * 5.0` & rotasi roda = `chassis_x / wheel_radius`) ter-evaluasi identik per frame tanpa bergantung JS/UI.

---

## §6. Kamera Timeline, Animasi Properti Lintas Domain & Handshake Fisika (`K-MOT10`–`K-MOT12`)

### Gap terverifikasi
`UniversalCamera` belum mendukung kurva F-Curve FOV/DoF maupun cut-sequencer berbasis marker; `UnifiedScene::sample_material_param` (`animation.rs`) hanya melakukan lerp linear polos tanpa `FcurveSpec`; dan transisi keyframe *Kinematic ↔ Ragdoll*, evaluasi *subframe* untuk *Motion Blur*, serta *Bake Physics → Clean F-Curves* masih terputus dari sistem Action/NLA.

### Kebutuhan lengkap
1. **Camera Animation, Path Timewarp & Cut Markers (`K-MOT10`) [A]:**
   - Ikat properti `UniversalCamera` (`pos`, `rot`, `fov_deg`, `focus_distance`, `f_stop`, plus rig `TrackTo`/`DampedTrack` target) langsung ke `AnimData` (`Action` + `FcurveSpec` + `NlaTrack`), sehingga LLM bisa menyusun *camera shake* prosedural via `FcurveModifier::Noise`, *dolly zoom* via kurva FOV, serta memperlambat/mempercepat gerak kamera di atas kurva Bézier 3D `FollowPath`.
   - Tambahkan **Camera Cut Sequencer** melalui `TimelineMarker { marker_kind: CameraCut(cam_id) }` agar perpindahan multi-kamera (shot A → shot B → close-up) berjalan deterministik di `UnifiedScene::evaluate_at()` & `render_video`.
2. **Animasi Properti Shader, Light, Modifier & Grease Pencil via F-Curve (`K-MOT11`) [A]:**
   - Migrasikan `material_keyframes` (`animation.rs`) serta kanal animasi **Lampu** (energi/warna/spot cone), **Shape Key `curval` / `eval_time`**, **Parameter Modifier** (`Build`, `Noise`, `Mask`), dan **Grease Pencil Layer/FX** agar dievaluasi lewat satu pipa `FcurveSpec` + `AnimData` (mengakhiri lerp linear polos per subsistem).
3. **Handshake Timeline ↔ Simulasi Fisika (`JoltPhysics`, `XPBD` & Subframe Blur) (`K-MOT12`) [A/B]:**
   - Sediakan channel boolean/float keyframe **`physics_kinematic_blend`** (`0.0 = ikut Action/NLA` ↔ `1.0 = simulasi Jolt Ragdoll/Dinamis penuh`) agar karakter dapat tersandung lalu jatuh secara fisika pada frame tertentu secara mulus.
   - Dukung evaluasi **`evaluation_time` pecahan (*subframe*)** di `UnifiedScene::evaluate_at()` + `SimulationWorld` untuk **Motion Blur** shutter multi-sample di renderer (`core/render-gpu` / `core/render-cpu`).
   - Sediakan operator **`bake_physics_to_action(simplify_tol)`**: membakar hasil simulasi `JoltPhysics` / `XPBD` / IK menjadi `ActionClip` + menjalankan `simplify_fcurve` agar hasilnya bisa diedit ulang oleh user/LLM di Graph Editor atau diekspor langsung ke `.glb`.
   - **Owner:** `core/motion/src/core/{timeline,sim}/`, `core/scene-core/src/unified_scene/{animation,evaluation}.rs`, `core/scene-core/src/bridges/rig_core_bridge.rs`.
   - **Gate:** uji kamera dengan 2 *CameraCut* + kurva FOV + `Noise` shake pada sub-frame `t = 1.25s`; uji perubahan `metallic`/`emissive` mengikuti F-Curve `Bounce` & `Cycles`; uji transisi karakter berjalan (NLA) ke Ragdoll Jolt di `t = 2.0s` lalu `bake_physics_to_action` ke `.glb`.

---

## §7. Kontrak LLM (`UniversalMotionDoc` & `aetheria_motion.gbnf`) + Tool `universal_motion`

### Gap terverifikasi
`UniversalMotionDoc` dan `aetheria_motion.gbnf` belum memaparkan `ActionClip`, `FcurveSpec`, `NlaTrack`/`NlaStrip`, `TimelineMarker`, `stagger`, maupun `DriverSpec`, memaksa LLM menulis timeline datar yang boros token.

### Kebutuhan lengkap
1. **Ekspansi Kompatibel `UniversalMotionDoc` (`contract.rs`) & `motion_ir.rs` [A]:**
   - Tambahkan field opsional (100% *backward compatible* dengan dokumen v1):
     - `actions: Vec<ActionClipSpec>` (definisi klip aksi reusable seperti `"walk_cycle"`, `"wave"`, `"sit_down"`).
     - `nlaTracks: Vec<NlaTrackSpec>` per entity/actor (`repeat`, `scale`, `blendMode`, `extendMode`, `blendIn`, `blendOut`, `reverse`, `boneMask`, `transitions`, `stripTimeCurve`).
     - `fcurveChannels: Vec<FcurveChannelSpec>` (mendukung `handles`, `interpolation`/`easing`, `extrapolation`, dan `modifiers`).
     - `drivers: Vec<SceneDriverSpec>` (terhubung ke `DriverSpec`).
     - `markers: Vec<TimelineMarkerSpec>` (event, beat, kata TTS, dan `cameraCut`).
2. **Perluas `grammar/aetheria_motion.gbnf` & `universal_motion_tool.rs` [A]:**
   - Pertahankan seluruh 16 op dasar (`move`..`constrain`) tetap sah; tambahkan operator komposisional tingkat tinggi: `action`, `nla_strip`, `nla_transition`, `fcurve`, `fmod`, `stagger`, `marker`, `driver`, `retime_range`, `simplify`, dan `camera_cut`.
   - Beri LLM ringkasan pengamatan deterministik (*telemetry*) saat memeriksa animasi: daftar Action & durasinya, konflik bone NLA, rentang keyframe, serta status *foot-slide* / kontinuitas Euler.
   - **Owner:** `core/motion/src/core/ir/{contract,motion_ir}.rs`, `core/motion/src/lang/mod.rs`, `grammar/aetheria_motion.gbnf`, `core/llm-runtime/src/tool/universal_motion_tool.rs`.
   - **Gate:** skrip LLM berdurasi 30 detik (berjalan 10× loop + menoleh + melambai + *camera shake* `Noise` + 2 perpindahan kamera + sinkron marker kata) tervalidasi GBNF, ter-compile menjadi `< 50` item JSON ringkas (vs ratusan keyframe mentah), dan dievaluasi mulus di `UnifiedScene`.

---

## §8. Penyatuan Studio UI Tipis (`MotionEditorSuite.tsx`) — Sesuai Model Headless `[C]`

### Gap terverifikasi
`MotionEditorSuite.tsx` dan `motionCurveMath.ts` mengevaluasi kurva, NLA, dan driver sendiri di TypeScript pada state 2D `VideoComposition.props` terpisah dari `core/motion` / `UnifiedScene`.

### Kebutuhan lengkap
1. **Hapus Duplikasi Evaluator TS (`apps/src/components/studio/timeline/motionCurveMath.ts`) [C]:**
   - Pindahkan seluruh sumber kebenaran kalkulasi ke `core/motion` via `core/studio-host`. `motionCurveMath.ts` hanya boleh mempertahankan helper format UI ringan (konversi piksel SVG/layar, warna track), bukan mesin evaluasi `evaluateFcurveAt` / `evaluateNlaStripsAt` / `evaluateDriverAt` tandingan!
2. **Hubungkan `MotionEditorSuite.tsx` (Mode Ringan *Inspect & Tweak*) ke `UnifiedScene` [C]:**
   - Jadikan 4 tab (`Dope Sheet`, `Graph Editor`, `NLA`, `Drivers`) membaca langsung `AnimData` dari `UnifiedScene` aktif (`core/studio-host/src/studio/`), sehingga user dapat:
     - melihat di mana LLM menaruh keyframe/marker/NLA strip;
     - menggeser strip NLA, mengubah handle easing dasar, atau melakukan *retime* timing keyframe dengan mouse bila perlu sentuhan manual;
     - langsung melihat viewport 3D WebGPU bergerak persis sama dengan render akhir FFmpeg MP4.
   - **Tidak perlu** membuat ulang editor kurva desktop Blender berskala raksasa (seperti editor Python drivers kompleks atau ratusan operator seleksi mouse) karena authoring primer tetap berasal dari LLM headless.
   - **Owner:** `apps/src/components/studio/timeline/`, `core/studio-host/src/studio/`, `core/scene-core/`.
   - **Gate:** E2E Playwright Studio: kirim dokumen NLA + FCurve ke `UnifiedScene` → buka tab NLA & Graph Editor di `Timeline` → geser ujung strip NLA atau titik keyframe → nilai dievaluasi oleh Rust `core/motion` dan posisi bone 3D pada scrub timeline langsung berubah konsisten.

---

## §9. Ringkasan Cakupan & Peta Pemilik

| Area | Owner Utama (`AGENTS.md` & `docs/MOTION.md`) | File Kritis |
|---|---|---|
| Action, Slot, AnimData, `FcurveSpec` 2D Bézier, Modifiers, Euler Filter & Simplify | `core/motion` | `core/ir/{contract,motion_ir}.rs`, `core/timeline/{action,interpolation,curve_ops}.rs` |
| NLA Tracks, 5 Blend Modes, Transitions, Meta, Timewarp & Bake | `core/motion` | `core/timeline/overlay.rs` |
| Dope Sheet Ops (`stagger`, `retime`, `cycle_aware`), Markers & Sound-to-Samples | `core/motion`, `core/audio` | `core/timeline/dope_ops.rs`, `character_actions.rs` |
| Driver Registry, Camera Sequencer, Properti FCurve & Physics Bake/Blend | `core/motion`, `core/scene-core` | `core/timeline/{driver_eval,world}.rs`, `core/scene-core/src/unified_scene/{animation,evaluation}.rs` |
| Kontrak LLM `UniversalMotionDoc` v2, GBNF & Tool | `core/motion`, `core/llm-runtime` | `contract.rs`, `grammar/aetheria_motion.gbnf`, `tool/universal_motion_tool.rs` |
| Penyatuan UI Tipis `MotionEditorSuite.tsx` & Hapus Evaluator TS | `apps/`, `core/studio-host` | `apps/src/components/studio/timeline/{MotionEditorSuite,motionCurveMath}.*`, `core/studio-host/src/studio/` |

---

## §10. Urutan Pengerjaan (Fase Eksekusi Terukur)

1. **Fase A — Tutup Kabel Terputus `core/motion` ↔ `UnifiedScene`:**
   - Integrasikan `FcurveSpec`, `NlaMotionClip`/`NlaTrack`, dan `DriverSpec` yang sudah ada ke `AnimData` pada `UnifiedScene::evaluate_at()`, sekaligus ganti lerp linear polos di `animation.rs` (`material_keyframes`, dll.) menjadi `FcurveSpec`.
2. **Fase B — Lengkapi Kernel F-Curve & NLA Blender Parity (`[B]`):**
   - Tambah 2D Bézier handle + `correct_bezpart` + 10 Penner easing parameter penuh + modifier stack berurutan (`influence`, `sfra..efra`, `FnGenerator additive`, `FMod_Envelope`, `FPoint` samples) + `euler_discontinuity_filter` + `simplify_fcurve`.
   - Tingkatkan `overlay.rs` ke 5 Blend Mode (termasuk `Combine`), 3 Extend Mode, `repeat`, `scale`, `reverse`, `Transition`, `Meta`, `animated_strip_time`, dan `bake_nla_to_action`.
3. **Fase C — Action Slots, Dope Ops, Camera/Physics Handshake & Kontrak LLM Headless:**
   - Tambah `ActionClip` + `ActionSlot`, `stagger_hierarchy`, `Cycle-Aware` + `KeyingSets`, `TimelineMarker` sinkron `.words.json` + `CameraCut`, `physics_kinematic_blend` + `bake_physics_to_action`, lalu perluas `UniversalMotionDoc`, `aetheria_motion.gbnf`, dan `universal_motion_tool.rs`.
4. **Fase D — Hubungkan UI Tipis `MotionEditorSuite.tsx`:**
   - Hapus duplikasi evaluator di `motionCurveMath.ts` dan sambungkan `MotionEditorSuite.tsx` via `core/studio-host` ke `UnifiedScene`.

---

## §11. Non-Goals (Yang Sengaja Dikeluarkan)

- Tidak membangun ulang kloning penuh UI desktop Graph Editor / Dope Sheet / NLA Editor Blender (ratusan shortcut manipulasi mouse, auto-scrolling curve channels kompleks, atau NLA strip editor visual multi-window); Studio UI hanya melayani *visual inspection & quick timing/curve tweaking*.
- Tidak mempertahankan evaluator animasi di TypeScript (`motionCurveMath.ts` evaluator duplikat harus dipensiunkan sesuai [`docs/STUDIO.md`](docs/STUDIO.md) §3).
- Tidak memindahkan logika tulang/IK/skinning ke `core/motion` — IK/Rig/ShapeKeys tetap milik `core/rigging` per [`docs/RIG.md`](docs/RIG.md) dan [`docs/MOTION.md`](docs/MOTION.md).

---

## §12. Cara Verifikasi (Gate Penutup)

1. **Oracle Numerik (`cargo test -p motion`):**
   - Uji `FcurveSpec` (2D Bézier `correct_bezpart`, `Cycles(Offset)`, `Noise`, `Stepped`, `Elastic`) melawan sampel oracle kurva Blender (`max diff < 1e-4`).
   - Uji NLA multi-track (`Combine`, `Add`, `Transition`, `animated_strip_time`, `bone_mask`) serta `bake_nla_to_action` dan `euler_discontinuity_filter`.
2. **Uji Headless LLM & `UnifiedScene` (`cargo test -p scene-core` & `-p llm-runtime`):**
   - Validasi `UniversalMotionDoc` + `aetheria_motion.gbnf` untuk klip loop + overlay + F-Curve modifier + marker audio + camera cut, lalu pastikan `UnifiedScene::evaluate_at()` & ekspor `.glb`/MP4 identik tanpa jitter.
3. **Uji Studio UI (`vitest` + Playwright):**
   - Pastikan `MotionEditorSuite.tsx` tidak lagi mengevaluasi kurva lokal terputus, dan editing ringan di `Dope`/`Graph`/`NLA` memperbarui state `UnifiedScene` secara langsung.
