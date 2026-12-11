# Kebutuhan Rigging & Skinning Setara Blender — Daftar Kerja Lengkap (0-Gap Audit Section 3)

- **Tanggal:** 11 Desember 2026
- **Acuan audit:** perbandingan langsung kode Blender `github.com/blender/blender` @ `065ab41fcccc5451775000235a745af0d48f4cb2` (HEAD `main`, 11 Des 2026) vs Aetheria HEAD `0904518`.
- **Ruang lingkup:** Section 3 (**Rigging & Skinning**): membuat kerangka tulang (*armature*), sistem kendali (*control rig* dengan IK/FK, B-Bone, dan constraint stack), skinning & auto-weighting, *shape keys* untuk ekspresi wajah dan *corrective shapes*, serta add-on *auto-rigging* modular bawaan setara **Rigify** untuk mempercepat pembuatan rig karakter manusia maupun hewan (beserta retargeting & export produksi).
- **Sifat dokumen:** daftar kebutuhan & sensus gap penuh tanpa pemangkasan (bukan laporan status selesai). Setiap klaim di bawah ini **terbukti dari pembacaan kode langsung kedua sisi**, bukan asumsi atau klaim dokumen lama.

---

## 0. Definisi "setara" yang dipakai dokumen ini

| Tingkat | Arti | Target |
|---|---|---|
| **A. Hasil akhir setara** | Untuk input mesh, metarig/skeleton, constraint, target IK, dan bobot shape key yang sama, pose akhir, deformasi kulit (LBS/DQS/CoR/B-Bone), ekspresi wajah, dan export `.glb`/`.vrm` setara Blender pada kasus umum yang diuji | Wajib untuk semua item di dokumen ini |
| **B. Algoritma setara** | Kelas algoritma sama (mis. Baran & Popovic cotangent-Laplacian Bone Heat + ray visibility, iTaSC/WSDLS damped least squares, Dual Quaternion pivot + shear correction, B-Bone spline Bezier bersegmen, Le & Hodgins CoR, ARKit/Relative-key chaining) | Dikejar untuk item yang ditandai `[B]` |
| **C. Workflow interaktif setara** | Pengalaman edit tulang, pose, weight paint, keyframing, dan generate Rigify di UI | Hanya bila ditandai `[C]`; proyek tetap mengutamakan alur deklaratif/headless + viewport Studio yang terhubung ke `UnifiedScene`, sehingga `[C]` berarti *setara perilaku*, bukan identik UX desktop |

### Baseline audit: apa yang sudah ada di Aetheria (dan kondisi kabelnya)

Audit kode `core/rigging` (70 file `.rs`), `core/scene-core/src/bridges/rig_core_bridge.rs`, `core/scene-core/src/unified_scene/evaluation.rs`, `grammar/aetheria_rig.gbnf`, `core/llm-runtime/src/tool/rig_studio/definition.rs`, dan `apps/src/components/studio/` menemukan **arsitektur dua lapis yang baru terhubung sebagian**:

1. **Lapisan Runtime `UnifiedScene` (`RigSystem` + `Rig-Pipe`):** `core/rigging/src/core/graph/skeleton.rs`, `drivers/constraints.rs`, `deform/skinning.rs`, `deform/gvb.rs`, `shapekeys/mod.rs`, `graph/rig_scene.rs`, dan `lang/mod.rs` (`grammar/aetheria_rig.gbnf`, 13 operator: `bone`, `chain`, `mirror`, `ik`, `aim`, `copy_rot`, `limit`, `ctrl`, `driver`, `pose`, `bind_rigid`, `bind_auto`, `bind_gvb`).
   - **Yang sudah berfungsi nyata di `RigSystem`:** topologi tulang dasar (`head`, `tail`, `local_pos`, `local_rot`, `limits`), evaluasi constraint 4-tahap (`Driver`, `LimitRotation`, `LimitLocation`, `CopyRot`, `AimAt`, FABRIK `IkChain`, `ChildOf`, `CopyTransforms`), `snap_fk_to_ik` / `snap_ik_target_from_fk`, retargeting `retarget_pose_from` / `retarget_clip_from`, Geodesic Voxel Binding (`bind_forma_mesh_geodesic_voxel`), LBS & DQS, serta `ShapeKeyBank` dengan 9 key `ARKIT_STANDARD_KEYS`, 8 key `VISEME_PHONEME_KEYS`, dan `PoseCorrectiveDriver` (1–2 tulang angle ramp).
   - **Temuan gap di `RigSystem`:**
     - `RigBone` belum punya `roll`, `connected` flag, `hinge` (*inherit rotation* toggle), `inherit_scale_mode`, `no_deform`, `b_bone` (segments/handles/curves/easing), `bone_collections`, `bone_color`, maupun `custom_shape` widget.
     - `RigConstraint` baru memuat **8** varian vs **30** tipe `eBConstraint_Types` di Blender (tidak ada `DampedTrack`, `LockedTrack`, `StretchTo`, `SplineIK`, `TrackTo`, `Action`, `Armature`, `Transform`, `MaintainVolume`, `Shrinkwrap`, `Floor`, `LimitDistance`, `LimitScale`, `CopyScale`, `Pivot`, dll.).
     - `IkChain` hanya FABRIK polos — tidak punya Pole Target + `pole_angle`, Chain Length `0`, per-axis stiffness, stretch DOF (`ikstretch`), atau Damped Least Squares / Whole-Body solver.
2. **Lapisan `RigGraph` & `bind/`/`solve/` yang kaya tetapi terputus dari `RigSystem`/`UnifiedScene`:** di `core/rigging/src/{core/graph/rig.rs,bind/,solve/,lint/,core/anim/dsl.rs}` sudah ada `solve_two_bone_ik`, `solve_sdls_ik`, `solve_whole_body_ik` (CoM + multi-effector SDLS), `DeformMode::Cor` (`compute_cor_centers` + `evaluate_cor_skinning`), `bake_twist_bones` (`bind/twist.rs`), `SkinQualityReport` (`auto_tune_skin`), `build_standard_biped_rig`, `build_quadruped_rig_3d`, sistem `Rig2D`, dan suite `lint_rig_and_clip` (BVH swept-CCD, foot slide, LDLJ, skin collapse).
   - **Temuan audit kabel terputus:**
     - `core/scene-core/src/bridges/rig_core_bridge.rs` (`build_skinned_mesh_data_with_poses`) hanya bercabang pada `use_dqs` (`evaluate_dqs_skinning` vs `evaluate_lbs_skinning`), dan `unified_scene/evaluation.rs` (baris 524) selalu mengirim `true` (`DQS`) — **`evaluate_cor_skinning` (`DeformMode::Cor`), `bake_twist_bones`, `solve_sdls_ik`, dan `solve_whole_body_ik` tidak pernah dipanggil di pipeline `UnifiedScene` maupun `RigSystem`**.
     - `core/rigging/src/bind/skin.rs` mendefinisikan enum `SkinMethod::{Rigid, GeodesicVoxel, BoneHeat, Bbw}`, tetapi **`BoneHeat` dan `Bbw` belum punya implementasi sama sekali** di seluruh crate `core/rigging`; fungsi `compute_heat_auto_weights` di `core/deform/skinning.rs` hanyalah aproksimasi jarak-normal radial lokal, **bukan** solver cotangent-Laplacian Baran & Popovic (2007).
3. **Add-on Rigify & Metarig:** `core/rigging/src/core/anim/addon.rs` (`RigProfileAddon`, `ExporterAddon`, `LintRuleAddon`, `BoneDryAddon`) hanya merupakan trait *validasi & export profil tulang game engine*, **bukan** generator metarig modular (3-tier `ORG`/`MCH`/`DEF`, `SwitchParent`, paw/quadruped/bird/shark/wolf/horse/human/face metarigs, custom `WGT-*` shapes, non-destructive regeneration, dan Rig UI). Di `bind/props.rs` baru ada 1 pembuat kapsul sederhana 3D (`build_quadruped_rig_3d`), bukan arsitektur Rigify.
4. **Shape Keys & Export glTF:** `ShapeKeyBank` selalu menjepit bobot pada `0.0..=1.0`, tidak punya `slidermin`/`slidermax`, tidak punya per-shape-key `vgroup` mask, tidak punya chaining basis key (`KeyBlock.relative`), tidak punya evaluasi kurva absolut (`LINEAR`/`CARDINAL`/`BSPLINE`/`CATMULL_ROM`), hanya punya **9** dari **52** ARKit keys, tidak menaikkan/menghitung ulang normal & tangent setelah morph di `poly_mesh_to_mesh_data` jika bukan skinned mesh, dan `export_arbitrary_rig_glb_bytes` di `rig_core_bridge.rs` **belum mengekspor glTF morph targets (`targets`)** sama sekali.
5. **UI Studio Rigging & Weight Paint:** `RigStudioPanel.tsx` / `RigMannequinModal.tsx` adalah editor *pin mannequin* 2D berbasis `rig-film.json`, sedangkan `UnifiedCharacterStudioPanel.tsx` menggunakan `TransformGizmoControls` pada entitas scene — **belum ada** mode Armature Edit, mode Pose langsung di viewport 3D (seleksi tulang, FK/IK gizmo, tombol Snap FK↔IK, Pose Library, Breakdowner), panel Weight Paint interaktif (heatmap bobot, brush Smooth/Paint/Gradient, auto-normalize, mirror weights), panel Shape Key & Driver editor, maupun antarmuka "Generate Rigify Rig".

---

## 3A. Kernel Matematika yang Diambil dari Blender — Arsitektur Tetap Milik Aetheria

Sesuai arahan arsitektur di [`docs/RIG.md`](docs/RIG.md) dan [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), jalur eksekusi yang disahkan adalah: **ambil spesifikasi matematika dan perilaku evaluasi dari kode Blender (`source/blender/animrig`, `source/blender/ikplugin`, `intern/iksolver`, `intern/itasc`, `source/blender/blenkernel/intern/{armature,armature_deform,constraint,key}.cc`, `editors/armature/{meshlaplacian,armature_skinning,pose_lib_2,pose_slide}.cc`, `editors/sculpt_paint/mesh/paint_*.cc`, serta `scripts/addons_core/rigify/`) pada pin `065ab41f`, lalu implementasikan secara idiomatik Rust di crate pemilik Aetheria (`core/rigging`, `core/scene-core`, `core/motion`, `core/llm-runtime`, `apps/`).**

### Aturan main (berlaku untuk semua kernel di bawah)

1. **Sumber kebenaran rumus = kode Blender pada pin `065ab41f`.** Setiap kernel mengutip file/fungsi asal Blender; tidak mengarang perilaku constraint, roll axis, atau fallback.
2. **Tulis ulang dalam Rust idiomatik (`glam` / `Vec3` / `PolyMesh`), bukan salin C++/Python Blender.** Semua struktur tetap milik Aetheria (`RigSystem`, `RigBone`, `RigConstraint`, `SkinBinding`, `ShapeKeyBank`, `PolyMesh`).
3. **Konvensi sumbu tulang konsisten dengan Blender & Z-up Aetheria.** Seperti Blender, sumbu memanjang tulang lokal adalah `+Y` (`head` → `tail`), sumbu tekuk utama dan putaran berpusat di X/Z yang dikontrol skalar `roll`, dan domain internal Aetheria (`geometry`, `rigging`, `scene-core`) tetap Z-up; bridge ke GPU/glTF tetap melakukan konversi Y-up secara bersih di satu pintu.
4. **Satu lapisan otoritas (`RigSystem` + `RigGraph` disatukan bersih).** Kemampuan yang terpecah di `RigGraph` (`DeformMode::Cor`, `solve_sdls_ik`, `solve_whole_body_ik`, `bake_twist_bones`, `skin_metrics`) harus dipersatukan ke antarmuka `RigSystem`/`RigConstraint`/`SkinBinding` atau disinkronkan lewat bridge agar `UnifiedScene` memakai satu model tulang yang utuh.
5. **Deterministik, transaksional, dan kompatibel GPU/glTF.** Evaluasi constraint/IK/driver harus idempoten (tidak mengakumulasi state antar-frame saat idle), mendukung batas `max 4` (atau `8`) bobot untuk jalur game-engine/glTF tanpa membatasi jumlah bone internal saat editing/DQS/CoR, serta menjaga deformasi non-manifold/zero-weight aman dari NaN.
6. **Bukti penyetaraan = oracle numerik + paritas pose/deformasi.** Setiap solver (Bone Heat, DQS pivot, B-Bone spline, iTaSC/SDLS, Constraint 30 tipe, Relative Shape Keys, Rigify generator) wajib diuji dengan *oracle test* yang membandingkan posisi vertex/tulang terdeformasi terhadap referensi Blender pada test rig manusia, kuadruped, wajah, dan rantai fleksibel.

### Kernel yang diambil (Section 3 — Lengkap K-RIG1 s/d K-RIG24)

| # | Kernel (asal Blender @ `065ab41f`) | Yang diambil | Kondisi Aetheria kini | Owner |
|---|---|---|---|---|
| K-RIG1 | **Armature Datablock, Roll Axis, Custom Props & Inherit Scale** — `DNA_armature_types.h` (`Bone`, `eBone_Flag`, `eBone_InheritScaleMode`, `BoneCollection`, `BoneColor`), `armature.cc` (`vec_roll_to_mat3_normalized`, `mat3_to_vec_roll`, `BKE_bone_parent_transform_calc_from_matrices`) | Transform tulang lengkap dari `head`/`tail`/`roll`, flag `CONNECTED`, `HINGE` (lepas rotasi parent), `NO_DEFORM`, `LOCAL_LOCATION`, `RELATIVE_PARENTING`, **6 mode Inherit Scale** (`FULL`, `FIX_SHEAR`, `AVERAGE`, `NONE`, `ALIGNED`, `NONE_LEGACY`), `BoneCollection` + solo + Selection Sets, `BoneColor`, **Per-Bone Custom Properties** (`min`/`max`/`soft_min`/`soft_max`/`default` untuk switch UI/driver), serta **Object-to-Bone Parenting (`PARBONE`)** | `RigBone` (`skeleton.rs`) hanya punya `head`, `tail`, `local_pos`, `local_rot`, `limits`; `RigSystem.controls` hanya map skalar global tanpa properti typed per tulang maupun parenting prop langsung ke tulang | `core/rigging` + `core/scene-core` |
| K-RIG2 | **Bendy Bones (B-Bone) Spline Segmented Armature** — `DNA_armature_types.h`, `DNA_action_types.h`, `armature.cc` (`BKE_pchan_bbone_handles_get`, `BKE_pchan_bbone_spline_params_get`, `BKE_pchan_bbone_spline_compute`), `armature_deform.cc` (`BKE_pchan_bbone_deform_segment_index`, `b_bone_deform`) | Subdivisi tulang melengkung hingga $N$ segmen Bezier kubik: handle `Auto`/`Absolute`/`Relative`/`Tangent`, `roll1/2`, `curve_in/out_{x,z}`, `ease1/2`, `scale_in/out[3]`, `BBONE_ADD_PARENT_END_ROLL`, `BBONE_SCALE_EASING`, serta distribusi deformasi vertex antar-segmen `mat4` | **Tidak ada** (tulang selalu segmen lurus tunggal; deformasi paha/bahu/tulang belakang/ekor melengkung bergantung sepenuhnya pada pemotongan manual atau `twist.rs` terpisah) | `core/rigging` + `core/scene-core` |
| K-RIG3 | **Naming Conventions, Symmetry, Roll Recalc & Rest Pose Ops** — `editors/armature/{armature_naming,armature_edit,armature_add,pose_transform}.cc`, `pose_edit.cc` | Deteksi & flipping nama standar (`.L`/`.R`, `_L`/`_R`, `Left`/`Right`), **`Auto-Name by Axis`**, **`Duplicate and Rename`**, operator **Symmetrize** penuh (tulang, roll, B-bone, IK limits, custom shape, bone collections, constraints), **X-Axis Mirror Edit**, dan **`Apply Pose as Rest Pose`** (termasuk opsi update mesh/bind pose & `Flip Quaternions` hemisphere) | `RigSkeleton::mirror_bones` (`skeleton.rs`) hanya menyalin cermin nama/posisi X tulang mentah di awal konstruksi; tidak ada Auto-Name by Axis, Symmetrize lengkap, maupun `Apply Pose as Rest Pose` | `core/rigging` (+ `apps/`) |
| K-RIG4 | **Constraint Stack Lengkap (30 Tipe) & Evaluasi Space** — `DNA_constraint_types.h` (`eBConstraint_Types`), `blenkernel/intern/constraint.cc` (`constraint_targets_get`, `childof_evaluate`, `trackto_evaluate`, `damptrack_evaluate`, `locktrack_evaluate`, `stretchto_evaluate`, `splineik_evaluate`, `action_evaluate`, `armature_evaluate`, `transform_evaluate`, `samevol_evaluate`, `shrinkwrap_evaluate`, `clamp_to_evaluate`, `minmax_evaluate`, `distlimit_evaluate`, `pivotcon_evaluate`) | Konversi matriks antar 5 space (`WORLD`, `CUSTOM`, `POSE`, `LOCAL_WITH_PARENT`, `LOCAL`), `influence` `[0..1]`, inverse constraint (`constinv`), serta rumus seluruh 30 constraint termasuk **Track** (`DampedTrack` quaternion shortest-arc, `LockedTrack`, `TrackTo`), **StretchTo** (eksponen volume `X/Z`), **MaintainVolume**, **Action** (F-Curve pose terpicu tulang/driver), **Armature** (blend matriks multi-target berbobot seperti skinning tulang-ke-tulang!), **SplineIK**, **Transformation** (remap loc/rot/scale + extrapolate), **Floor**, **LimitDistance**, **ClampTo**, dan **Shrinkwrap** | `RigConstraint` (`constraints.rs`) baru berisi **8** varian (`IkChain`, `AimAt`, `CopyRot`, `CopyTransforms`, `LimitRotation`, `LimitLocation`, `ChildOf`, `Driver`); belum ada mode Space lengkap, belum ada `Action`/`Armature`/`StretchTo`/`SplineIK`/`DampedTrack`/`LockedTrack`/`CopyScale`/`LimitScale`/`Transform`/`MaintainVolume`/`Floor`/`ClampTo`/`Shrinkwrap` | `core/rigging` (`core/drivers/`) |
| K-RIG5 | **Standard IK Solver + Pole Target, Stretch & Per-DOF Stiffness** — `source/blender/ikplugin/intern/iksolver_plugin.cc`, `intern/iksolver/intern/{IK_Solver.cpp,IK_QSegment.cpp,IK_QJacobianSolver.cpp}` | Rantai IK N-tulang + **Pole Target** & `pole_angle` untuk menentukan bidang tekuk siku/lutut secara deterministik, `chainlen = 0` (hingga root), orientasi akhir (`use_rotation`, `rotweight`), per-bone `ikstretch` (pemanjangan elastis rantai), `stiffness[3]` (tahanan rotasi per sumbu), lock axes (`IK_NO_X/Y/Z`), `limitmin`/`limitmax` IK terpisah dari Visual Limit | `IkChain` (`constraints.rs`) hanya FABRIK polos dengan limit rotasi dasar; `solve_two_bone_ik` & `solve_sdls_ik` hanya ada di `solve/` untuk `RigGraph` dan belum memiliki pole-target angle/ikstretch gaya Blender maupun wiring ke `RigSystem` | `core/rigging` (`core/drivers/` + `solve/`) |
| K-RIG6 | **iTaSC & Multi-Target / Whole-Body Solver** — `source/blender/ikplugin/intern/itasc_plugin.cc`, `intern/itasc/{WSDLSSolver,WDLSSolver,Armature,CopyPose,Distance,Scene}.cpp` | Solver Jacobian berprioritas & terbobot (*Weighted Damped Least Squares* / *Selective Damped Least Squares*) untuk banyak target serentak (posisi + rotasi + jarak + CoM balance) dengan mode `Animation` dan `Simulation` (velocity/feedback clamp) | `solve_sdls_ik` & `solve_whole_body_ik` sudah ada di `core/rigging/src/solve/`, tetapi **terisolasi di `RigGraph`** — belum menjadi mode solver pilihan di `RigSystem`/`RigConstraint` | `core/rigging` |
| K-RIG7 | **Spline IK Solver** — `constraint.cc` (`splineik_evaluate`), `BKE_armature_splineik_init_tree` | Mengikuti panjang/parameter kurva Bezier/NURBS sepanjang rantai tulang, mode pembagian segmen (`Even Divisions`, `Chain Offset`), dan 4 mode kompensasi skala melintang XZ (`None`, `Bone Original`, `Inverse Scale`, `Volume Preserve`) | **Tidak ada** di `core/rigging` (ekor/tentakel/tulang belakang panjang masih pakai FABRIK/FK manual) | `core/rigging` + `core/geometry` (kurva) |
| K-RIG8 | **FK/IK Snapping & Dynamic Space Switching** — `rigify/utils/animation.py` (`add_generic_snap_fk_to_ik`), `rigify/utils/switch_parent.py` (`SwitchParentBuilder`), `animrig/intern/visualkey.cc` | Snap FK→IK (salin matriks world pose IK ke saluran FK) & Snap IK→FK (**termasuk menghitung ulang posisi Pole Target** di bidang siku/lutut & panjang stretch + heel pivot kaki), SwitchParent berbasis `Armature` multi-target constraint + script/operator konversi *Visual Keying* tanpa lompatan frame | `RigSystem` baru punya `snap_fk_to_ik_in_place` & `snap_ik_from_fk` polos tanpa pole vector recovery, tanpa stretch/heel snap, tanpa `SwitchParent`, dan tanpa *Visual Keying* batch di timeline | `core/rigging` + `core/motion` |
| K-RIG9 | **Armature Deform Mixer (LBS + DQS Pivot/Scale + Envelope + Multi-Modifier)** — `armature_deform.cc` (`BoneDeformLinearMixer`, `BoneDeformDualQuaternionMixer`, `add_weighted_dq_dq_pivot`, `distfactor_to_bone`, `BONE_MULT_VG_ENV`) | Hybrid mixer: Vertex Groups + fallback/perkalian Bone Envelopes (`rad_head`/`rad_tail`/`dist` kapsul falloff), Dual Quaternion dengan koreksi *scale/shear* dan normal/deform matrix (`vert_deform_mats`) agar preserve volume tetap presisi pada tulang berskala, serta **CoR (Le & Hodgins 2016)** yang sudah ada di Aetheria | `deform/gvb.rs` & `bind/cor.rs` sudah punya LBS, DQS, & CoR, tetapi **`rig_core_bridge.rs` belum mendukung `DeformMode::Cor`, belum mendukung `Bone Envelopes`, belum punya `DQS + scale-shear matrix correction` Blender, maupun `Multi-Modifier` blending** | `core/rigging` + `core/scene-core` |
| K-RIG10 | **Auto-Weighting I: Bone Heat (Baran & Popovic 2007) + Ray Visibility** — `editors/armature/meshlaplacian.cc` (`heat_ray_tree_create`, `heat_set_H`, `heat_laplacian_create`, `heat_bone_weighting`, `heat_limit_weight`) | Konstruksi sistem Laplacian cotangent mesh $(L - H)\mathbf{w} = H\mathbf{p}$, komputasi visibilitas ray-cast BVH dari setiap vertex ke segmen tulang (atau segmen B-Bone) agar bobot tidak bocor menembus paha kiri→kanan atau lengan→badan, *taper threshold*, serta simetri X-mirror | `SkinMethod::BoneHeat` baru **enum stub** di `bind/skin.rs`; `compute_heat_auto_weights` di `deform/skinning.rs` baru rumus jarak & sudut normal lokal yang bisa bocor antar-lapisan mesh | `core/rigging` (`bind/`) |
| K-RIG11 | **Auto-Weighting II: Geodesic Voxel, BBW & Envelope Weighting** — `core/rigging/src/bind/gvb.rs`, `bind/skin.rs`, `editors/armature/armature_skinning.cc` (`envelope_bone_weighting`) | Menyambungkan `bind_geodesic_voxel` + CoR sebagai jalur default produksi pada mesh multi-part/non-manifold, mengimplementasikan **Bounded Biharmonic Weights (`SkinMethod::Bbw`)** (solve biharmonik $\Delta^2 w = 0$ dgn batas $[0,1]$ & *partition of unity*) untuk karakter elastis/kartun, serta **Envelope Weighting** untuk rig kapsul cepat | `GeodesicVoxel` sudah ada (`bind/gvb.rs` + `deform/gvb.rs`) dan terpasang di `Rig-Pipe` `bind_gvb`; **`SkinMethod::Bbw` masih unimplemented stub**, Envelope Weighting belum ada | `core/rigging` (`bind/` + `deform/`) |
| K-RIG12 | **Secondary Deformers, Dynamic Weight Modifiers & Mask** — `MOD_{correctivesmooth,meshdeform,surfacedeform,lattice,laplaciandeform,mask,weightvgedit,weightvgmix,weightvgproximity}.cc` | **Corrective Smooth** (Laplacian smoothing + delta rest/bind), **Mesh Deform** (harmonic cage Green/MVC weights), **Surface Deform**, **Lattice** riggable, **Laplacian Deform** (hook anchor + preservasi detail), **Mask Modifier** (sembunyikan kulit di bawah baju berbasis vertex group), serta **Dynamic Weight Modifiers** (*Vertex Weight Edit*, *Mix*, *Proximity* pra-Armature) | Tidak ada dalam stack deformasi pasca/pra-Armature pada `RigSystem` maupun `UnifiedScene` | `core/rigging` + `core/geometry` + `core/scene-core` |
| K-RIG13 | **Weight Transfer, Paint Brushes, Selection Masking & Hygiene Ops** — `paint_weight.cc`, `paint_vertex_weight_ops.cc`, `MOD_datatransfer.cc` | Brush Weight Paint (`Mix`, `Add`, `Subtract`, `Blur`, `Average`, `Smear`, `Gradient Linear/Radial`) dgn falloff `Sphere`/`Projected` & `Backface Culling`, **Vertex/Face Selection Masking** (pembatas brush/Smooth/Bone Heat pada seleksi saja), **Multi-Paint**, **Auto-Normalize** + **Lock Groups**, inspector bobot per-vertex (`Copy`/`Prune`), Mirror Weights (topology/X-coord), Normalize All, Clean, Quantize, Levels, Smooth (berdasar subset `All`/`DeformPoseBones`/`Active`), Limit Total (max 4/8), serta **Transfer Weights** (`NearestFaceInterpolated`/`Projected`/`NearestVertex`/`Topology`) | `VertexWeights` (`skinning.rs`) terkunci keras maksimal **4** tulang dan belum ada weight brush, selection masking, multi-paint, gradient, lock, normalize-all editor ops, mirror weights, maupun transfer weights antar-mesh | `core/rigging` + `core/geometry` + `apps/` |
| K-RIG14 | **Twist / Bendy Roll Bone Extraction (`twist.rs` -> `RigSystem`)** — `core/rigging/src/bind/twist.rs` (`bake_twist_bones`), `rigify/rigs/limbs/limb_rigs.py` | Split segmen bobot lengan bawah/atas/paha ke $K$ tulang twist beserta constraint distribusi `swing_twist` (atau B-Bone segmen otomatis) untuk mencegah efek *"candy-wrapper"* saat menggunakan LBS di game engine/glTF/VRM | `bake_twist_bones` sudah ada untuk `RigGraph` di `bind/twist.rs`, tetapi **belum tersedia di `RigSystem`, `Rig-Pipe`, maupun pipeline `Rigify`**, sehingga eksport `.glb` LBS menderita twist collapse kecuali pakai `RigGraph` terpisah | `core/rigging` |
| K-RIG15 | **Shape Keys Penuh, Operators & Hierarchy Tree** — `DNA_key_types.h`, `blenkernel/intern/key.cc`, `editors/object/{object_shapekey,interface_template_shape_key_tree}.cc` | Dukungan `slidermin` / `slidermax` tak terkunci (`-1.0..2.0`), per-key `vgroup` vertex mask, **chaining `relative` key**, `MUTE` / `LOCKED_SHAPE` / **`Pin (Solo)`**, `KEY_NORMAL` **Absolute Timeline** (`Linear`/`Cardinal`/`BSpline`/`Catmull-Rom`), operator **`Join as Shapes`**, `Duplicate`, `Make Basis` / `Apply to Basis`, `Blend from Shape`, `Re-Time`, `Topology Mirror`, **Shape Key Tree Folders**, normal/tangent recompute, serta export **glTF Morph Targets (`targets`)** | `ShapeKeyBank` (`shapekeys/mod.rs`) menjepit `weight.clamp(0.0, 1.0)`, tanpa `vgroup`, tanpa `relative` key chaining, tanpa `Absolute` spline, tanpa `Join as Shapes`/folders/pin, dan `rig_core_bridge.rs` belum menulis morph `targets` ke `.glb` | `core/rigging` + `core/scene-core` (+ `core/render-gpu`) |
| K-RIG16 | **Driver System, RBF / PSD Pose-Space Deformation & Sculp-in-Pose Correctives** — `animrig/intern/driver.cc`, `blenkernel/intern/fcurve_driver.cc` | Evaluasi Driver F-Curve berbasis variabel `Transform Channel`, `Rotational Difference`, `Distance`, dan `Single Property` dengan ekspresi terbatasi aman (tanpa eksekusi kode arbitrer) + F-Curve modifier/ramp, kombinasi multi-key (*combination shapes* `min`/`mul`), **RBF / PSD interpolator** untuk sendi bahu/pinggul multi-DOF, serta alur *Sculpt Corrective Shape Key* di atas mesh terdeformasi Armature (membalikkan matriks deformasi pose lokal `inv_mat` ke koordinat rest!) | `PoseCorrectiveDriver` hanya menangani sudut skalar dari 1 atau rata-rata 2 tulang (`bone_b`) dengan ramp linear; tidak ada Distance/RotDiff/Prop driver, combination shapes, RBF/PSD, maupun inverse-pose corrective sculpting | `core/rigging` + `core/motion` + `core/geometry` |
| K-RIG17 | **Facial Rigging Standar: ARKit 52 + FACS + Rigify `super_face` Bone+Morph Hybrid** — `rigify/rigs/faces/super_face.py` & `rigs/face/{skin_eye,skin_jaw,basic_tongue}.py` | Standar penamaan penuh **52 ARKit blendshapes** + viseme lip-sync, serta rig tulang wajah modular ala Rigify (`jaw` + master mouth/lips, `eyelid` + aim `eyes`/`eye.L/R`, `brow`, `cheek`, `nose`, `tongue`, `teeth`, `ear`) menggunakan **B-Bone + `skin/` nodes** agar wajah bisa dianimasikan dengan kontrol vektor sekaligus *corrective/ARKit shape keys* | `ARKIT_STANDARD_KEYS` (`shapekeys/mod.rs`) baru memuat **9** nama simbolik dari 52 ARKit lengkap; tidak ada rig tulang wajah sama sekali (`super_face` / eye aim / eyelid follow / jaw master) | `core/rigging` |
| K-RIG18 | **Rigify 3-Tier Generator Engine (`ORG`/`MCH`/`DEF` + Stage Pipeline + Regenerate)** — `rigify/generate.py`, `rigify/base_rig.py`, `rigify/base_generate.py` | Arsitektur **Metarig → Generator 8-stage** (`initialize`, `prepare_bones`, `generate_bones`, `parent_bones`, `configure_bones`, `preapply_bones`, `apply_bones`, `rig_bones`, `finalize`) menghasilkan **4 keluarga tulang terpisah**: `ORG-*` (skeleton asal terlindung), `MCH-*` (mekanisme tersembunyi), `DEF-*` (tulang deformasi murni), `Ctrl` + `WGT-*` (custom mesh widgets) + `root` — mendukung **non-destructive regenerate** (mempertahankan binding mesh & bone collections) dan generasi **Rig UI properties/script** otomatis | **Tidak ada** — `addon.rs` hanya menyediakan trait lint/export; `build_*` langsung membuat tulang datar tanpa lapisan `ORG`/`MCH`/`DEF` dan tidak bisa di-generate ulang dari metarig tanpa merusak scene | `core/rigging` + `core/scene-core` |
| K-RIG19 | **Katalog Metarig, Modular Rig Types & Feature Sets (Setara Rigify Lengkap)** — `rigify/metarigs/` (`human`, `Basic/{basic_human,basic_quadruped}`, `Animals/{bird,cat,horse,shark,wolf}`), `rigify/rigs/{limbs,spines,face,faces,skin,basic,experimental}/`, `feature_set_list.py`, `rot_mode.py`, `utils/action_layers.py` | Komponen komposisional per-rantai (`limbs.*`, `spines.*`, `faces.super_face`, `face.*`, `skin.*`, `basic.*`, `experimental.super_chain`) + **8 Metarig preset** (Human, Basic Human, Basic Quadruped, Cat, Wolf, Horse, Bird + sayap bulu, Shark) + **Custom Feature Sets** (paket rig ekstensi pihak ke-3), `ActionLayerBuilder`, konverter keyframe **Rotation Mode (`Quat ↔ Euler`)**, serta handshake ke **Secondary Spring/Jiggle Bones (`core/motion`)** | Baru ada `build_standard_biped_rig` & `build_quadruped_rig_3d` (kapsul statis 15 link pada `RigGraph`); belum ada modular rig types, Feature Sets, konverter rot_mode, maupun kontrak handshake Rigify ↔ `core/motion` spring/jiggle | `core/rigging` + `core/motion` + `core/llm-runtime` (`Rig-Pipe`) |
| K-RIG20 | **Custom Bone Widgets (`WGT-*`), Bone Collections & UI Organisasi** — `rigify/rigs/widgets.py`, `rigify/utils/{widgets_basic,widgets_special,layers}.py`, `DNA_armature_types.h` (`BoneCollection`, `BoneColor`) | Pembentuk geometri wireframe/mesh widget (`Cube`, `Circle`, `Sphere`, `Gear`, `Limb`, `Paw`, `Foot`, `Palm`, `Arrow`, `Root`, `Face`, `Eye`, `Jaw`) berorientasi pada tulang terkait + grup Bone Collections bertingkat dengan tombol visibility/solo UI (`IK`, `FK`, `Tweak`, `Face`, `Face Detail`, `Fingers`, `Torso`, `Root`) dan warna semantik otomatis | `BoneCollection`, `BoneColor`, dan `custom_shape` widget **tidak ada sama sekali** di `RigSystem` maupun `UnifiedWebglViewport` | `core/rigging` + `core/render-gpu` + `apps/` |
| K-RIG21 | **Pose Library, Breakdowner & Animasi Pose Tools** — `editors/armature/{pose_lib_2,pose_slide,pose_transform}.cc`, `animrig/intern/{pose,keyframing,visualkey}.cc` | Asset Pose Library (simpan/terapkan/blend pose sebagian tulang terpilih, **Flip Pose** simetris `.L`/`.R`), **Pose Slide tools** (*Push from Breakdown*, *Relax*, *Breakdowner* 0..100% + overshoot, *Blend to Neighbor*, *Blend with Rest*, *Propagate Pose*), Copy/Paste Pose + Copy X-Flipped, serta *Bake Visual Transform* & *Keying Sets* | Belum ada sistem Pose Library, Breakdown/Push/Relax slider, Flip Paste, atau Visual Keying Bake di Studio/RigSystem | `core/rigging` + `core/motion` + `apps/` |
| K-RIG22 | **Retargeting Lengkap, Foot-Locking & Motion Paths** — `core/rigging/src/core/graph/rig_scene.rs`, `DNA_action_types.h` (`bMotionPath`), `rigify/utils/action_layers.py` | Menyempurnakan `retarget_pose_from` / `retarget_clip_from` untuk mendukung perbedaan proporsi panjang kaki/lengan (pelvis/root height scaling), **IK target retarget + anti foot-sliding pass**, konversi orientasi tulang arbitrer saat impor **BVH / glTF / VRM / FBX**, Action Constraints / Rigify Action Layers, serta visualisasi **Motion Path** 3D lintasan head/tail bone di viewport | `retarget_pose_from` & `retarget_clip_from` baru mentransfer rotasi lokal berbasis `bone_map` tanpa skala tinggi root/pelvis, tanpa IK effector projection / ground pinning, dan tanpa Motion Path | `core/rigging` + `core/motion` + `core/render-gpu` |
| K-RIG23 | **Viewport 3D Pose Interaction, Bone Picking & Live Weight Paint Overlay** — `apps/src/components/studio/`, `core/render-gpu` | Seleksi tulang (raycast octahedron / stick / B-Bone / custom `WGT-*` shape), gizmo rotasi/translasi di space lokal tulang (`Local` Euler/Quat + `Normal` + `View`), drag langsung target IK & Pole Target, overlay **Weight Paint Heatmap** (merah→biru) + garis hubungan parent/constraint + toggle **X-Ray In Front**, dan live slider Shape Keys | `RigStudioPanel.tsx` hanya editor 2D mannequin pin `rig-film.json`; `UnifiedCharacterStudioPanel.tsx` baru mendukung gizmo entitas mesh utuh — belum bisa klik/putar tulang individual, drag IK pole, atau melihat heatmap weight paint di viewport 3D | `apps/` + `core/studio-host` + `core/render-gpu` |
| K-RIG24 | **Rig-Pipe GBNF, Tool `rig_studio` & Serialisasi `.glb`/`.vrm` Lengkap** — `grammar/aetheria_rig.gbnf`, `core/rigging/src/lang/mod.rs`, `core/scene-core/src/bridges/rig_core_bridge.rs` | Ekspansi `aetheria_rig.gbnf` dan `rig_studio` (tanpa merusak kompatibilitas 13 op dasar yang ada!) untuk mendeskripsikan B-Bone, Pole IK, Spine/Spline IK, seluruh Constraint, Bone Collection, Shape Key targets + drivers, Metarig / `rigify_generate`, `bone_heat`, `bbw`, `bake_twist`, `DeformMode::Cor`; serta eksport **glTF Morph Targets (`targets`)** + animasi bobot shape key + node extension `.vrm` | `aetheria_rig.gbnf` hanya punya 13 op dasar; `export_arbitrary_rig_glb_bytes` mengekspor skin + skeleton + animasi tulang, tetapi **belum mengekspor `targets` morph blendshapes** maupun `weights` animation channel | `core/rigging` + `core/scene-core` + `core/llm-runtime` |

### Yang sengaja TIDAK diambil (substrat tetap milik Aetheria)

- Struktur C/C++ Blender `bArmature`, `EditBone` linked list (`ListBase`), `bPoseChannel`, `CustomData`/`bke::Mesh`, dan DNA/RNA — Aetheria tetap memakai struct Rust aman-memori (`RigSystem`, `RigBone`, `RigSkeleton`, `PolyMesh`, `ShapeKeyBank`) dalam koordinat Z-up (`core/rigging` & `core/geometry`).
- Python runtime add-on `bpy` dan antarmuka `PanelLayout` Py-eval milik Rigify — generator rig, metarig katalog, dan aturan pembuatan `ORG`/`MCH`/`DEF` diterjemahkan ke mesin deklaratif Rust murni (`core/rigging`) yang juga bisa dipanggil langsung oleh manusia di Studio maupun oleh LLM melalui `Rig-Pipe` / JSON metarig spec.
- Eksekusi ekspresi Python bebas (`eval()`) pada Blender Drivers — Aetheria mengganti driver expression dengan **evaluator ekspresi matematis sandboxed deterministik** (variabel rig + operator matematika aman + kurva/RBF) agar aman untuk produksi dan agent runtime.
- Ketergantungan balik dari `core/rigging` ke `core/render-gpu` — sesuai [`docs/RIG.md`](docs/RIG.md) dan [`docs/RENDER.md`](docs/RENDER.md), semua math IK/skinning/constraint/Rigify tetap pure CPU di `core/rigging`, sedangkan GPU hanya merender mesh/widget/gizmo/heatmap hasil bridge `core/scene-core`.

---

## 3B. Sensus Sub-Katalog Blender vs Aetheria

### 1. Sensus Struktur Tulang, Display & Organisasi (`DNA_armature_types.h`, `DNA_action_types.h`)

| Fitur Blender (`065ab41f`) | Detail Blender | Status Aetheria (`0904518`) |
|---|---|---|
| **Display Modes** (`eArmature_Drawtype` & `eArmature_Flag`) | 5 mode: `Octahedral`, `Stick`, `B-Bone`, `Envelope`, `Wire` (+ `In Front` X-ray, `ARM_RESTPOS` Rest vs Pose Position, `ARM_DRAWAXES`, `ARM_DRAWNAMES`, `ARM_MIRROR_EDIT`) | **Tidak ada** (`RigBone` tidak punya mode visualisasi tulang maupun toggle Rest/Pose Position) |
| **Bone Hierarchy & Flags** (`eBone_Flag`) | `head`, `tail`, `roll`, `CONNECTED`, `HINGE` (no inherit rotation), `NO_DEFORM`, `LOCAL_LOCATION`, `RELATIVE_PARENTING`, `MULT_VG_ENV` | Hanya `id`, `parent`, `head`, `tail`, `local_pos`, `local_rot`, `limits` (`skeleton.rs`) |
| **Inherit Scale Modes** (`eBone_InheritScaleMode`) | 6 mode: `FULL`, `FIX_SHEAR`, `AVERAGE`, `NONE`, `ALIGNED`, `NONE_LEGACY` | **Tidak ada** (tulang tidak membawa skala per-sumbu / mode pewarisan skala) |
| **Rotation Modes** (`eRotationModes`) | Quaternion (`WXYZ`), 6 Euler order (`XYZ..ZYX`), Axis-Angle per `bPoseChannel` | Hanya `glam::Quat` pada `local_rot` (Euler limit & driver baru konversi XYZ internal) |
| **Curved B-Bones** | `segments` (1..32), `bbone_mapping_mode` (`STRAIGHT`/`CURVED`), `roll1/2`, `curve_in/out_{x,z}`, `ease1/2`, `scale_in/out[3]`, `prev/next` handle mode (`AUTO`/`ABSOLUTE`/`RELATIVE`/`TANGENT`) + flag | **Tidak ada** |
| **Bone Collections & Colors** | Pohon `BoneCollection` hierarkis (multi-collection per bone), tombol visibility & `SOLO`, serta `BoneColor` (20 preset theme + custom normal/select/active RGB) | **Tidak ada** |
| **Custom Shapes (`WGT-*`)** | `custom` Mesh object, `custom_tx` display bone override, `custom_scale_xyz`, `custom_translation`, `custom_rotation_euler`, `custom_shape_wire_width` | **Tidak ada** |
| **Armature Edit & Symmetry Ops** | Extrude, Subdivide, Fill bone, Merge, Switch Direction, Separate, Parent (`Keep Offset`/`Connected`), **Symmetrize**, X-Mirror Edit, Bone Roll (`Recalculate` View/Z/X/Cursor/Active) | Hanya `add_bone`, `add_chain`, `mirror_bones` di `RigSkeleton` (programatis, belum lengkap Edit ops/roll recalc/symmetrize constraint) |

### 2. Sensus 30 Constraint Blender (`DNA_constraint_types.h`) vs Aetheria (`core/drivers/constraints.rs`)

| Kategori | Constraint Blender (30 tipe di `eBConstraint_Types`) | Status di Aetheria (`RigConstraint` 8 varian) |
|---|---|---|
| **Tracking / Aiming (4)** | `TRACKTO`, `DAMPTRACK`, `LOCKTRACK`, `(IK Aim)` | Parsial: hanya `AimAt` sederhana (1 tulang target/arah; belum ada `DampTrack` shortest-arc, `LockTrack` lock axis, atau `TrackTo` up-axis) |
| **Transform Copy (4)** | `LOCLIKE` (Copy Loc), `ROTLIKE` (Copy Rot), `SIZELIKE` (Copy Scale), `TRANSLIKE` (Copy Transforms) | Parsial: `CopyRot` & `CopyTransforms` ada (tanpa Mix mode Replace/Add/Before/After, tanpa per-axis toggle/invert, tanpa space selection penuh); **`CopyLocation` & `CopyScale` belum ada** |
| **Transform Limits (5)** | `LOCLIMIT`, `ROTLIMIT`, `SIZELIMIT`, `DISTLIMIT` (Inside/Outside/Surface), `MINMAX` (Floor) | Parsial: `LimitLocation` & `LimitRotation` ada; **`LimitScale`, `LimitDistance`, dan `Floor` belum ada** |
| **Transform Remap & Volume (3)** | `TRANSFORM` (Map Loc↔Rot↔Scale + extrapolate), `STRETCHTO` (volume preserve X/Z), `SAMEVOL` (Maintain Volume) | **Belum ada** (ada `Driver` 1-ke-1 `ctrl * mul + offset`, bukan Transform constraint antar-tulang/3-axis) |
| **Curve & Surface (4)** | `FOLLOWPATH`, `CLAMPTO`, `SHRINKWRAP`, `SPLINEIK` | **Belum ada** |
| **Relationship & Multi-Target (4)** | `CHILDOF` (parenting bebas + toggle axes + `Set Inverse`), `PIVOT`, `ACTION` (F-Curve driven by target channel!), `ARMATURE` (multi-bone weighted matrix blend + Preserve Volume) | Parsial: `ChildOf` ada (dasar; tanpa per-axis lock & tanpa Set Inverse otomatis); **`Pivot`, `Action`, dan `Armature` constraint belum ada** |
| **IK Solver (1)** | `KINEMATIC` (IK Chain + Pole Target + Pole Angle + Stretch + ChainLen + Weight Pos/Rot) | Parsial: `IkChain` (FABRIK tanpa Pole Target, tanpa `ikstretch`, tanpa `rotweight`, tanpa chainlen `0`) |
| **Tracking / Cache / Attribute (5)** | `FOLLOWTRACK`, `CAMERASOLVER`, `OBJECTSOLVER`, `TRANSFORM_CACHE`, `GEOMETRY_ATTRIBUTE` | N/A sebagian (VFX/Alembic/GeoNodes luar cakupan langsung kecuali `TRANSFORM_CACHE`/playback & `GEOMETRY_ATTRIBUTE` jika interop GeoNodes diperlukan) |

> **Catatan tambahan (`Driver`):** `RigConstraint::Driver` di Aetheria hanya menghubungkan 1 `source_ctrl` (`BTreeMap<String, f32>`) ke 1 `DriverChannel` (`PosX..Z`, `RotX..Z`) lewat rumus `val * multiplier + offset`. Belum mendukung pembacaan saluran tulang lain, rotational difference, distance, kurva keyframe F-Curve, atau ekspresi multi-variabel.

### 3. Sensus Solver IK & Simulasi Tulang (`ikplugin`, `iksolver`, `itasc`, `solve/`)

- **Blender:**
  - `Standard IK` (`IK_Solver.cpp` / `IK_QJacobianSolver`): N-bone tree (mendukung *multi-effector branching chains*), Pole Target, `chainlen = 0` ke root, per-bone `ikflag` (`NO_X/Y/Z`, `LIMIT_X/Y/Z`, `STRETCH`), `stiffness[3]`, `limitmin/max[3]`, `ikstretch`.
  - `iTaSC` (`itasc_plugin.cc` + `intern/itasc`): 2 solver (`WSDLSSolver` & `WDLSSolver`), constraint `CopyPose` + `Distance` + orientasi target, mode `Animation` vs `Simulation` (velocity/precision/reiteration).
  - `Spline IK`: mengarahkan N tulang mengikuti kurva Bezier/NURBS + skala XZ.
- **Aetheria:**
  - Di `RigSystem`: hanya FABRIK 1-rantai per `IkChain` constraint (`constraints.rs`), tanpa pole vector, tanpa stretch, tanpa branching tree IK, tanpa iTaSC/SDLS, tanpa Spline IK.
  - Di `RigGraph` (`core/rigging/src/solve/`): sudah memiliki `solve_two_bone_ik`, `fabrik`, `solve_sdls_ik`, `solve_whole_body_ik` (multi-effector + CoM balance), dan `xpbd` physics rig — **tetapi belum terpasang ke `RigSystem` / `UnifiedScene` karakter utama**.

### 4. Sensus Skinning, Auto-Weight & Weight Editing

| Fitur | Blender (`065ab41f`) | Aetheria (`0904518`) |
|---|---|---|
| **Runtime Deformers** | `LBS` (Vertex Groups), `DQS` (`Preserve Volume` + pivot + shear/scale deform matrix), `B-Bone segments`, `Bone Envelopes`, `Multi-Modifier` stack, `Armature vgroup mask` (+ Invert) | `LBS` (`evaluate_lbs_skinning`), `DQS` (`evaluate_dqs_skinning` — tanpa scale-shear matrix correction), `CoR` Le & Hodgins 2016 (**ada di `deform/gvb.rs` & `bind/cor.rs`, tapi belum dipanggil oleh `rig_core_bridge.rs`**); Envelope & Multi-Modifier belum ada |
| **Auto-Weight Generation** | 1. **Bone Heat** (cotangent Laplacian `meshlaplacian.cc` + BVH ray visibility + B-bone split + X-mirror)<br>2. **Bone Envelopes** (`envelope_bone_weighting` + `BONE_MULT_VG_ENV`)<br>3. **Empty Groups**<br>4. **Data Transfer -> Vertex Groups** (proyeksi antar-mesh) | 1. **Geodesic Voxel Binding** (`bind_forma_mesh_geodesic_voxel` — **sudah jalan**!)<br>2. **Rigid** (`bind_forma_mesh_rigid` — **sudah jalan**)<br>3. `bind_forma_mesh_auto` / `compute_heat_auto_weights` (hanya jarak-normal lokal, **bukan Bone Heat PDE!**)<br>4. `SkinMethod::{BoneHeat, Bbw}` (**stub enum kosong** di `bind/skin.rs`)<br>5. Transfer Weights & Envelope (**tidak ada**) |
| **Max Bones per Vertex** | Bebas (`MDeformWeight` per vertex jumlah fleksibel; *Limit Total* tersedia saat export) | Terkunci `[u16/usize; 4]` & `[f32; 4]` di `VertexWeights` (cukup untuk `.glb`, membatasi *high-fidelity* wajah/kain/B-Bone internal sebelum *Limit Total*) |
| **Post-Armature Mesh Deformers** | `Corrective Smooth`, `Mesh Deform` (harmonic cage), `Surface Deform`, `Lattice`, `Smooth` (Vertex Group) | **Tidak ada** di pipeline rigging |
| **Weight Paint & Group Ops** | Brush Draw/Blur/Average/Smear + Gradient Linear/Radial + Sample Weight + Auto-Normalize + Multi-Paint + Lock Groups + Normalize All + Levels + Smooth + Clean + Quantize + Limit Total + Mirror Vertex Groups (Geom & Topo) + Weights from Bones | **Hanya `auto_tune_skin` & `skin_metrics`** otomatis (*heat/strain check* & *Laplacian weight smoothing* non-interaktif); belum ada brush, gradient, lock, normalize-all editor ops, mirror weights, maupun limit total/transfer UI |

### 5. Sensus Shape Keys & Ekspresi Wajah

- **Blender (`DNA_key_types.h`, `key.cc`):**
  - `KEY_RELATIVE` (chaining bebas ke `KeyBlock *relative`, `curval` bebas di antara `slidermin`..`slidermax` termasuk negatif & `>1.0`, per-key `vgroup` vertex mask, `MUTE` & `LOCKED_SHAPE` flag, dukungan *Edit Mode* sculpt langsung + *Relative from Mix* / *New Shape from Mix* / *Apply Armature + Sculpt Corrective*).
  - `KEY_NORMAL` (Absolute keys berdasar `evaluation_time` dan 4 kurva interpolasi: `Linear`, `Cardinal`, `BSpline`, `Catmull-Rom`).
  - Driver penuh (`Transform Channel`, `RotDiff`, `Distance`, `SingleProp` + expression + F-Curve / combination).
  - Export glTF 2.0 penuh (`targets` POSITION/NORMAL + `weights` timeline).
- **Aetheria (`core/rigging/src/shapekeys/mod.rs`, `evaluation.rs`, `rig_core_bridge.rs`):**
  - `ShapeKeyBank`: hanya `KEY_RELATIVE` terhadap base mesh rest, bobot dijepit `0.0..=1.0`, tidak punya `vgroup` mask, tidak punya `relative` chaining, tidak punya `mute`/`locked`, tidak punya mode `KEY_NORMAL` (Absolute).
  - Preset: `ARKIT_STANDARD_KEYS` baru **9** kunci (`jawOpen`, `mouthSmile_L/R`, `eyeBlink_L/R`, `browInnerUp`, `browDown_L/R`, `cheekPuff`) dari 52 standar ARKit + 8 `VISEME_PHONEME_KEYS`.
  - Evaluasi di `unified_scene/evaluation.rs`: diaplikasikan CPU ke `PolyMesh` sebelum skinning; `PoseCorrectiveDriver` hanya membaca 1 atau 2 tulang sudut (`angle_rad`); **`export_arbitrary_rig_glb_bytes` belum menulis glTF morph `targets` sama sekali**.

### 6. Sensus Rigify (`scripts/addons_core/rigify/`) vs Aetheria (`core/anim/addon.rs`, `bind/`)

| Kategori Rigify (`065ab41f`) | Isi Blender Rigify Lengkap | Status Aetheria (`0904518`) |
|---|---|---|
| **Arsitektur Generator** | `generate.py` (8 stage) + `BaseRig` -> pemisahan `ORG-*`, `MCH-*`, `DEF-*`, `Ctrl`, `WGT-*` + `root` + non-destructive regenerate (`target_rig`) + auto Rig UI panel | **Tidak ada** (`RigProfileAddon` hanyalah validator nama & lint rule; Rig-Pipe langsung membuat 1 lapis tulang datar) |
| **Metarig Bawaan (8)** | `Human` (lengkap dgn `super_face`), `Basic Human`, `Basic Quadruped`, `Animals/Cat`, `Animals/Wolf`, `Animals/Horse`, `Animals/Bird` (sayap+bulu), `Animals/Shark` (ikan/sirip) | `build_standard_biped_rig` (biped proxy `RigGraph`), `build_quadruped_rig_3d` (15 kapsul `RigGraph`) — tidak terhubung ke `RigSystem` dan belum punya Human detail, Cat, Wolf, Horse, Bird, Shark, atau metarig editable |
| **Rig Type: `limbs/` (10 rig aktif)** | `arm`, `leg`, `paw`, `front_paw`, `rear_paw` (3-segmen digitigrade/unguligrade + heel + toe roll), `super_limb`, `super_finger`, `super_palm`, `simple_tentacle`, `spline_tentacle` | **Tidak ada** (belum ada rig kaki dgn heel roll/foot pivot, belum ada front/rear paw hewan, belum ada palm/finger curl master, belum ada tentakel B-Bone/spline) |
| **Rig Type: `spines/` (4 rig aktif)** | `super_spine` (FK/IK torso + pelvis pivot + chest + B-bone twist), `basic_spine`, `super_head` (neck/head follow toggle), `basic_tail` (FK+tweak+follow) | **Tidak ada** |
| **Rig Type: `faces/` & `face/` (4 rig aktif)** | `super_face` (complete 50+ face bone + eyelid/eye aim/lip/jaw/brow rig), `skin_eye`, `skin_jaw`, `basic_tongue` | **Tidak ada** (wajah hanya mengandalkan 9 morph keys & 8 visemes jika mesh diberi target manual) |
| **Rig Type: `skin/` & `basic/` (11 rig)** | `skin/{anchor,basic_chain,glue,skin_nodes,skin_parents,stretchy_chain,transform/basic}`, `basic/{copy_chain,pivot,raw_copy,super_copy}` | **Tidak ada** |
| **Rigify Utilities Kritis** | `SwitchParentBuilder` (dynamic parent space switch), `add_generic_snap_fk_to_ik` (+ bake range, pole recover, heel/stretch), `BoneCollections` UI rows & color sets, `widgets.py` (30+ widget mesh shapes), `ActionLayerBuilder` | Hanya `snap_fk_to_ik` & `snap_ik_target_from_fk` sederhana di `constraints.rs` |

---

## §1. Struktur Armature, Tulang, B-Bone & Organisasi (Aetheria `RigSystem`)

### Gap terverifikasi
`RigBone` (`core/rigging/src/core/graph/skeleton.rs`) belum mendukung sumbu `roll`, flag `connected`/`hinge`/`no_deform`, 6 mode `inherit_scale`, B-Bone bersegmen melengkung, mode rotasi Euler/Quaternion/Axis-Angle per bone, `BoneCollection`, warna tulang, maupun operasi Armature Edit (symmetrize, align roll, extrude/subdivide/switch direction).

### Kebutuhan lengkap
1. **Perluas `RigBone` & `RigSkeleton` (`core/rigging/src/core/graph/skeleton.rs`) [A/B]:**
   - Tambahkan properti rest-pose & pose-channel: `roll: f32`, `connected: bool`, `inherit_rotation: bool` (atau flag `hinge`), `inherit_scale: InheritScaleMode` (`Full`, `FixShear`, `Average`, `None`, `Aligned`), `deform: bool` (non-deform untuk `ORG`/`MCH`/`Ctrl`), `local_location: bool`, `relative_parenting: bool`, `rotation_mode: RotationMode` (`Quaternion`, `Euler(EulerOrder)`, `AxisAngle`), `euler_rot: [f32; 3]` sinkron ke `local_rot`, **Per-Bone Custom Properties (`custom_props: BTreeMap<String, BoneCustomProp>`)** dengan tipe float/int/bool + `min`/`max`/`soft_min`/`soft_max`/`default`, serta transform locks (`lock_loc: [bool; 3]`, `lock_rot: [bool; 3]`, `lock_scale: [bool; 3]`, `lock_rot_w: bool`).
   - Dukung **Object/Part-to-Bone Direct Parenting (`PARBONE` + `Keep Transform`)** di `UnifiedScene` untuk prop kaku (senjata, perisai, kacamata, topi) yang mengikuti tulang tanpa modifier kulit penuh.
   - Implementasikan fungsi akurat `vec_roll_to_mat3` & `mat3_to_vec_roll` (+ sumbu `+Y` memanjang tulang) dan `calc_parent_transform` (6 mode *inherit scale* + `hinge`) sesuai `armature.cc` [B].
2. **Dukungan Bendy Bones (B-Bone) [A/B]:**
   - Tambahkan `BBoneSettings` pada `RigBone`: `segments: u8` (`1..=32`), `mapping_mode` (`Straight`/`Curved`), `roll1`, `roll2`, `curve_in_x/z`, `curve_out_x/z`, `ease1`, `ease2`, `scale_in[3]`, `scale_out[3]`, `prev_type`/`next_type` (`Auto`/`Absolute`/`Relative`/`Tangent`), `prev_bone`/`next_bone`, `add_parent_end_roll`, `scale_easing`.
   - Implementasikan evaluator spline Kubik-Bezier B-Bone (`compute_bbone_segments` menghasilkan `segments` buah `Mat4` segmen) dan integrasikan dengan penamaan/indeksasi segmen pada skin deformer [B].
3. **Bone Collections, Colors & Display Attributes [A/C]:**
   - Tambahkan `BoneCollection` hierarkis (`name`, `parent`, `visible`, `solo`, `children`, `ui_row`, `ui_title`), mapping multi-koleksi per bone, **Bone Selection Sets** (simpan/pilih cepat grup tombol selektif), dan `BoneColor` preset/custom (`normal`, `select`, `active`).
   - Tambahkan metadata tampilan tulang (`DrawType`: `Octahedral`, `Stick`, `BBone`, `Envelope`, `Wire`; `use_in_front` X-Ray; toggle **Rest Position vs Pose Position** (`rest_position: bool`) untuk menginspeksi/memahat mesh pada posisi bind tanpa menghapus animasi pose; `show_axes`, `show_names`, `use_custom_shapes`; envelope radii `head_radius`, `tail_radius`, `envelope_dist`; `custom_shape` widget ref + offset/scale/rot/wire-width).
4. **Operasi Editing, Symmetry & Rest-Pose Conversion Armature [A/C]:**
   - Sediakan fungsi deterministik di `core/rigging`: `subdivide_bone(n)`, `extrude_bone`, `extrude_to_cursor`, `duplicate_and_rename`, `fill_bone(head_bone, tail_bone)`, `switch_direction`, `merge_bones`, `separate_armature`, `auto_name_by_axis` (`Left/Right`, `Front/Back`, `Top/Bottom`), `recalculate_roll(mode: Tangent|ZPos|ZNeg|XPos|XNeg|View|Cursor)`, `flip_quaternions` (flip hemisphere tanpa ubah orientasi untuk cegah SLERP spin), **`apply_pose_as_rest_pose`** (termasuk opsi tulang terpilih & recalc rest-mesh/bind agar karakter A-pose bisa diubah ke T-pose rest tanpa merusak skinning), dan **`symmetrize_skeleton`** yang mencerminkan `head`/`tail`/nama `.L`/`.R`, `roll`, `BBoneSettings`, `JointLimits`, `BoneCollection`, dan `RigConstraint`.
   - **Owner:** `core/rigging/src/core/graph/skeleton.rs` (serta `core/rigging/src/core/graph/bbone.rs` terpisah agar modul tetap kecil per [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) §3).
   - **Gate:** uji unit `vec_roll_to_mat3` round-trip (`err < 1e-6`), uji 6 mode `InheritScale` + `Hinge` terhadap oracle matriks Blender, uji `symmetrize_skeleton` mencerminkan rantai lengan lengkap + roll + constraint tanpa asimetri.

---

## §2. Constraint Stack Penuh, Space Evaluation & Solvers (IK / iTaSC / Spline IK)

### Gap terverifikasi
`RigConstraint` (`constraints.rs`) baru punya 8 varian tanpa space evaluation penuh; IK hanya FABRIK polos; `solve_sdls_ik` dan `solve_whole_body_ik` masih terpisah di `RigGraph`; tidak ada Pole Target/Stretch IK maupun Spline IK.

### Kebutuhan lengkap
1. **Model Evaluasi Constraint & Ruang Transformasi (5 Space) [A/B]:**
   - Setiap `RigConstraint` wajib membawa: `name`, `enabled`, `influence: f32`, `owner_space: ConstraintSpace`, `target_space: ConstraintSpace` (`World`, `Pose`, `LocalWithParent`, `Local`, `CustomObject/Bone`), optional `target_bone` / `subtarget`, serta `constinv: Option<Mat4>`.
   - Urutan evaluasi per pose channel mengikuti tumpukan constraint berurutan milik masing-masing bone secara topologis (disertai deteksi dependency cycle yang dilaporkan rapi, bukan deadlock), bukan 4 fase kaku global saja — dengan perlakuan khusus untuk solver rantai IK di dalam tumpukan seperti Blender [B].
2. **Lengkapi 25+ Constraint Rigging Esensial dari Katalog 30 Tipe Blender [A/B]:**
   - *Tracking:* `DampedTrack` (shortest-arc quaternion tanpa gimbal flip), `LockedTrack` (putar di 1 sumbu terkunci menghadap target), `TrackTo` (tracking axis + up axis), menjaga `AimAt` tetap kompatibel ke belakang.
   - *Transform Copy & Remap:* `CopyLocation` (per-axis X/Y/Z, invert, offset), `CopyRotation` (Euler order & mix mode `Replace`/`Add`/`Before`/`After`), `CopyScale` (uniform/power/offset/additive), `CopyTransforms` (`Replace`/`Before Full`/`Before Split`/`After`), `Transformation` (map range loc/rot/scale sumber -> loc/rot/scale tujuan + `extrapolate`).
   - *Limits & Floor:* `LimitLocation`, `LimitRotation`, `LimitScale`, `LimitDistance` (`Inside`/`Outside`/`OnSurface`), `Floor` (`+X/-X/+Y/-Y/+Z/-Z` + `use_rotation` + `offset`).
   - *Stretch, Volume & Surface/Curve:* `StretchTo` (skala sepanjang Y + kompensasi volume `sqrt`/`smooth`/none X/Z + `rest_length` + `bulge`), `MaintainVolume` (jaga `sx * sy * sz == volume`), `FollowPath` (posisi + follow curve tangent dari `Curve`/`AttributedCurve`), `ClampTo`, `Shrinkwrap` (`NearestSurface`/`Project`/`NearestVertex`/`TargetNormalProject` terhadap entitas mesh di `UnifiedScene`).
   - *Relationship & Driver Tulang:* `ChildOf` (toggle loc X/Y/Z, rot X/Y/Z, scale X/Y/Z + helper `compute_child_of_inverse()`), `Pivot` (offset titik putar bersyarat sudut/always), **`Action` constraint** (evaluasi clip pose lokal/action ke bone berdasar nilai transform bone target!), dan **`Armature` constraint** (blend matriks berbobot beberapa bone target, mendukung Preserve Volume DQS — fondasi *dynamic parent switching*).
3. **Standard IK Engine Upgrade (Pole Target, Stretch & DOF Stiffness) [A/B]:**
   - Perluas `IkChain` (`SolverKind::BlenderIk`): `pole_target` (bone / world pos), `pole_angle_rad`, `chain_length` (`0` = sampai root), `use_tail`, `use_stretch` (`ikstretch` per-tulang), `use_rotation` (`rotweight`), `pos_weight`, per-tulang `ik_stiffness: [f32; 3]`, `ik_lock: [bool; 3]`, serta batas `ik_limit_min/max: [f32; 3]` terpisah dari constraint `LimitRotation`.
   - Sediakan solver Jacobian damped least squares / analytic 2-bone+pole hybrid (`solve/ik_2bone.rs` & `solve/ik_sdls.rs` dijembatani ke `RigSystem`) sehingga rantai lengan/kaki dengan `pole_target` tidak pernah mengalami "knee pop" atau sudut berbalik tidak deterministik [B].
4. **Spline IK & iTaSC / Whole-Body Solver di `RigSystem` [A/B]:**
   - Implementasikan `SplineIK` (`chain_count`, `curve_ref`, `even_divisions`, `chain_offset`, `y_scale_mode`: `None`/`FitCurve`/`BoneOriginal`, `xz_scale_mode`: `None`/`BoneOriginal`/`InverseScale`/`VolumePreserve`) menggunakan evaluator kurva 3D presisi f64 di `core/geometry` (`eval_bezier_3d`, `eval_nurbs_3d`) — syarat wajib ekor naga, tentakel, tulang belakang elastis, dan belalai.
   - Integrasikan `solve_sdls_ik` & `solve_whole_body_ik` (CoM target + multi-effector serentak, setara iTaSC `WDLS`/`WSDL` + `CopyPose` + `Distance`) sebagai mode `IkSolverKind::ItascWdls` / `WholeBodySdls` pada `RigSystem` dan `UnifiedScene`.
5. **FK/IK Snapping Penuh & Dynamic Space Switching [A/B]:**
   - Lengkapi `snap_ik_from_fk` agar menghitung **posisi Pole Target optimal** (proyeksi garis tegak lurus dari joint tengah siku/lutut menjauhi garis pangkal→ujung) + menyesuaikan `ikstretch` + menyelaraskan *foot roll / heel control* jika ada.
   - Tambahkan mekanisme **Dynamic Space Switching** (`SwitchParent`) + operator **Bake Visual Keyframes** untuk mengubah parent tangan (`World` ↔ `Root` ↔ `Chest` ↔ `Head` ↔ `Prop`) tanpa geseran pose satu piksel pun di frame transisi.
   - **Owner:** `core/rigging/src/core/drivers/` (pecah per keluarga constraint ke subfolder `constraints/*.rs` sesuai one-feature-per-file), `core/rigging/src/solve/`, dan `core/rigging/src/core/graph/rig_scene.rs`.
   - **Gate:** uji numerik setiap dari 25+ constraint terhadap nilai oracle; uji Pole Target 360° orbit pada siku/lutut (angle error `< 0.1°`); uji Spline IK pada rantai 12 tulang mengikuti kurva Bezier 3D dengan `VolumePreserve`; uji Whole-Body SDLS menyentuh 2 target tangan sambil menjaga kaki di lantai & CoM seimbang.

---

## §3. Skinning, Deformers & Auto-Weighting (Zero-Gap K-RIG9 s/d K-RIG14)

### Gap terverifikasi
`rig_core_bridge.rs` belum memanggil `evaluate_cor_skinning` (`DeformMode::Cor`); `SkinMethod::{BoneHeat, Bbw}` masih kosong; `compute_heat_auto_weights` belum berupa cotangent-Laplacian + ray visibility; tidak ada Envelope weighting, Weight Transfer antar-mesh, DQS scale correction, B-Bone deform, `Corrective Smooth` / `Mesh Deform` / `Surface Deform`, maupun bridge `bake_twist_bones` di `RigSystem`.

### Kebutuhan lengkap
1. **Unified Deform Mode di `RigSystem` & `rig_core_bridge.rs` [A/B]:**
   - Tambahkan field `deform_mode: DeformMode` (`Lbs`, `Dqs`, `Cor`) dan `preserve_volume_scale_fix: bool` pada `SkinBinding` (atau per-part setting di `UnifiedScene`).
   - Sambungkan `evaluate_cor_skinning` (`core/deform/gvb.rs` / `bind/cor.rs`) langsung ke `build_skinned_mesh_data_with_poses` (`rig_core_bridge.rs`) dan `unified_scene/evaluation.rs` sehingga `CoR` bisa dipilih pada karakter produksi maupun preview.
   - Tingkatkan `evaluate_dqs_skinning` agar mendukung **skala non-seragam & shear** (metode *DQS + pivot + linear scale-shear matrix* seperti `BoneDeformDualQuaternionMixer` di `armature_deform.cc`) serta dukungan **B-Bone segmen weight splitting** pada tulang bertipe B-Bone [B].
   - Tambahkan dukungan **Bone Envelope Deform** (fallback ketika vertex tidak berada di vertex group, plus opsi `mult_vg_env` mengalikan bobot vertex group dengan falloff kapsul tulang).
   - Hilangkan batasan keras `[4]` pada representasi *editing/authoring* internal (ubah `VertexWeights` menjadi vektor bobot fleksibel, mis. `SmallVec<[(u16, f32); 8]>` / `Vec<(u16, f32)>` terurut di `SkinBinding`, dengan fungsi eksplisit `limit_total(max_influences = 4)` + re-normalize saat mengemas ke buffer GPU `JOINTS_0`/`WEIGHTS_0` glTF 2.0 atau opsional `JOINTS_1`/`WEIGHTS_1` untuk 8 bobot).
2. **Auto-Weighting I: Bone Heat Sejati (Baran & Popovic 2007) [B]:**
   - Implementasikan `SkinMethod::BoneHeat` (`core/rigging/src/bind/bone_heat.rs`) mengikuti `meshlaplacian.cc`:
     - Bangun BVH segitiga mesh untuk menguji garis pandang (*ray occlusion*) vertex → segmen tulang (memutus kebocoran paha kiri↔kanan, jari berdekatan, lengan↔dada).
     - Hitung matriks Laplacian cotangent $L$ pada segitiga mesh + koefisien konduktivitas termal diagonal $H$ berdasar jarak kuadrat terpendek $d^2$ ke sumber tulang terdekat yang *visible*.
     - Selesaikan sistem linier simetris positif definit $(L - H)\mathbf{w}_j = H\mathbf{p}_j$ per tulang deformasi aktif (memakai solver sparse Conjugate Gradient / Cholesky murni Rust, menangani pulau mesh terpisah via fallback geodesik/jarak aman tanpa NaN).
     - Terapkan `heat_limit_weight` taper & opsi simetri X-mirror.
3. **Auto-Weighting II: Bounded Biharmonic Weights (`Bbw`), Envelope Weighting & Weight Transfer [B]:**
   - Implementasikan `SkinMethod::Bbw` (`core/rigging/src/bind/bbw.rs`): minimisasi energi biharmonik $\frac{1}{2} \mathbf{w}^T (L M^{-1} L) \mathbf{w}$ dengan kendala $0 \le w_j \le 1$ dan $\sum w_j = 1$ memakai ADMM/projected solver — menghasilkan transisi ultra-halus bebas lonjakan lokal untuk karakter kartun & properti non-convex.
   - Implementasikan **Envelope Weighting** (`bind_from_envelopes`) dari radius `head_radius`/`tail_radius`/`envelope_dist`.
   - Implementasikan **Transfer Weights (`transfer_skin_weights`)**: memproyeksikan bobot kulit dari mesh sumber (mis. tubuh karakter) ke mesh target berbeda topologi (mis. baju, rok, jaket, rambut, armor) melalui 4 mode pemetaan Blender (`NearestFaceInterpolated`, `ProjectedFaceInterpolated`, `NearestVertex`, `Topology`) dan **Topology/Laplacian post-smooth** agar baju tidak menembus kulit saat animasi [A/B].
4. **Twist Bone Generator terhubung ke `RigSystem` [A]:**
   - Jembatani `bind/twist.rs` (`bake_twist_bones`) agar bekerja langsung di atas `RigSkeleton` + `RigConstraint` + `SkinBinding`: membuat tulang `DEF-*_twist_0..k` non-interaktif yang membagi rotasi `swing_twist` dari tulang ujung (`hand`/`foot`) ke lengan/paha untuk kompatibilitas LBS 100% di Unreal/Unity/glTF/VRM.
5. **Dynamic Weight Modifiers, Mask & Post-Armature Secondary Deformers [A/B]:**
   - Tambahkan ke pipeline deformasi pra/pasca-Armature (`RigSystem` / `UnifiedScene`):
     - **`VertexWeightEdit` / `VertexWeightMix` / `VertexWeightProximity`**: modifier dinamis pra-Armature yang mengubah bobot vertex group berdasar jarak target, kurva falloff, atau penggabungan antar-grup secara prosedural per frame.
     - **`Mask` modifier**: menyembunyikan segitiga kulit yang tertutup armor/pakaian berdasarkan vertex group (atau seleksi bone) supaya mesh badan tidak pernah *poke-through*.
     - **`CorrectiveSmooth` modifier**: pasca-Armature Laplacian smoothing berulang dengan penyimpanan selisih rest/bind delta (menghilangkan lipatan tajam di bahu/siku/pinggul saat LBS ekstrem).
     - **`MeshDeform` (Cage Binding)**: bobot koordinat harmonik / Mean Value Coordinates dari cage tertutup beresolusi rendah ke mesh baju/rambut beresolusi tinggi.
     - **`SurfaceDeform`**: pengikatan titik mesh target pada permukaan segitiga mesh sumber bergerak (untuk emblem, tali, kancing, dan detail permukaan).
     - **`LaplacianDeform`**: deformasi hook berjangkar dengan pelestarian detail kurvatur lokal Laplacian permukaan.
     - **`Lattice` Rig Deformer**: deformasi trilinear/B-spline 3D grid ter-skin oleh tulang.
6. **Operasi Editing Weight, Masking & Hygiene Produksi (`core/rigging/src/core/deform/weight_ops.rs`) [A/C]:**
   - Sediakan fungsi murni yang dipanggil oleh CLI/LLM maupun Brush Studio: `paint_weight_stroke` (`Mix`/`Add`/`Subtract`/`Blur`/`Average`/`Smear` + mode falloff `Sphere`/`Projected` & `Backface Culling`), **Vertex/Face Selection Masking** (membatasi kuas, Smooth, dan Bone Heat hanya pada vertex/face terseleksi), **Multi-Paint** (skala proporsional beberapa tulang terpilih sekaligus), `weight_gradient` (`Linear`/`Radial`), `set_weight`, `sample_weight`, `weight_from_bones` (selektif pada tulang terpilih saja), `normalize_all` (dengan `lock_active` & `subset: All | DeformPoseBones | Active`), `clean_weights(limit)`, `quantize_weights(steps)`, `levels_weights(offset, gain)`, `smooth_weights(factor, iterations, expand)`, `limit_total(max_bones)`, inspector per-vertex (`copy_vertex_weights` & `prune`), serta `mirror_vertex_groups` (topologi & spasial X-mirror).
   - **Owner:** `core/rigging/src/{bind,core/deform}/`, `core/scene-core/src/bridges/rig_core_bridge.rs`, `core/scene-core/src/unified_scene/evaluation.rs`.
   - **Gate:** uji `BoneHeat` pada karakter T-pose dengan jarak celah antarkaki tipis & jari rapat — nol bobot bocor antar-kaki/jari (`< 1e-4`); uji `TransferWeights` baju ke torso saat pose jongkok — deviasi tembus permukaan berkurang di bawah ambang lint; uji `DeformMode::Cor` & `DQS`+`CorrectiveSmooth` pada putaran lengan `150°` menunjukkan volume preservation tanpa *candy-wrapper* collapse dan terverifikasi lewat `skin_quality`.

---

## §4. Shape Keys, Ekspresi Wajah (ARKit/FACS) & Drivers / PSD

### Gap terverifikasi
`ShapeKeyBank` hanya mendukung relative delta terhadap rest mesh dengan jepitan `weight.clamp(0.0, 1.0)`, tanpa `vgroup` mask, tanpa `relative` chaining, tanpa `Absolute` spline keys, hanya 9 dari 52 ARKit blendshapes, driver sudut 1–2 tulang sederhana tanpa RBF/combination/inverse-pose corrective sculpt, dan export `.glb` tanpa `morph targets`.

### Kebutuhan lengkap
1. **Perluas Model `ShapeKeyBank` & `ShapeKeyTarget` (`core/rigging/src/shapekeys/mod.rs`) [A/B]:**
   - Tambahkan field & flag:
     - `mode: ShapeKeyMode` (`Relative`, `Absolute`).
     - Per target (`KeyBlock`): `slider_min: f32` (mis. `-1.0`), `slider_max: f32` (mis. `2.0`), `weight: f32` (**tidak** dijepit ke `0..1`, dijepit ke `slider_min..=slider_max`), `relative_to: Option<String>` (basis key chaining; `None` = rest mesh), `vgroup: Option<String>` (mask bobot per vertex dari `SkinBinding`/vertex group sehingga 1 ekspresi `smile` mudah dibagi menjadi `smile_L` dan `smile_R`!), `mute: bool`, `locked_shape: bool`, `pin: bool` (*solo preview* saat sculpting/inspeksi), `folder: Option<String>` (**Shape Key Tree / Folders** untuk merapikan puluhan ARKit & corrective keys), serta `interpolation: KeyInterpolation` (`Linear`, `Cardinal`, `BSpline`, `CatmullRom`).
     - Dukungan *relative normal deltas* opsional (`normal_deltas`) + rekomputasi smooth normal & tangent MikkTSpace pasca-evaluasi morph agar pencahayaan/bayangan wajah pada sudut ekstrem tidak artefak *flat shading* [A].
2. **Evaluasi Shape Key Berjenjang (`Absolute` & `Relative`) [B]:**
   - Mode `Relative`: jalankan akumulasi berantai mengikuti graf `relative_to` (deteksi siklus), mengalikan `weight * vgroup_mask[vi]` sesuai `key_evaluate_relative_float3` di `key.cc`.
   - Mode `Absolute`: evaluasi 4 keyframe sekeliling `eval_time` memakai kurva `Linear`/`Cardinal`/`BSpline`/`Catmull-Rom` sesuai `key_evaluate_absolute` di `key.cc`.
   - Sediakan operasi pengelola Shape Key lengkap setara `object_shapekey.cc`: `join_as_shapes` (salin bentuk mesh lain bertopologi sama menjadi shape key baru), `duplicate_shape_key`, `new_shape_from_mix`, `make_basis_key` & `apply_to_basis_key`, `blend_from_shape` (blending selektif antar shape key pada vertex terpilih), `retime_absolute_keys`, `clear_shape_keys`, `create_mirror_shape_key` (otomatis tukar vertex simetris `X ↔ -X`, baik spasial maupun **Topology Mirror**!), `transfer_shape_key`, `split_lr_via_vgroup`, dan **`sculpt_corrective_in_pose`** (menerapkan inverse matriks deformasi skinning lokal per vertex `pose_deform_mat⁻¹` dari selisih sculpt di ruang pose kembali ke delta *rest space* Shape Key!).
3. **Standar Ekspresi Wajah Lengkap & Lip-Sync [A]:**
   - Lengkapi katalog konstan & validator di `core/rigging/src/shapekeys/`: **52 kunci penuh ARKit Blendshapes** (`eyeBlinkLeft/Right`, `eyeLookDown/In/Out/Up`, `eyeSquint`, `eyeWide`, `jawForward/Left/Right/Open`, `mouthClose`, `mouthFunnel`, `mouthPucker`, `mouthLeft/Right`, `mouthSmileLeft/Right`, `mouthFrownLeft/Right`, `mouthDimpleLeft/Right`, `mouthStretchLeft/Right`, `mouthRollLower/Upper`, `mouthShrugLower/Upper`, `mouthPressLeft/Right`, `mouthLowerDownLeft/Right`, `mouthUpperUpLeft/Right`, `browDownLeft/Right`, `browInnerUp`, `browOuterUpLeft/Right`, `cheekPuff`, `cheekSquintLeft/Right`, `noseSneerLeft/Right`, `tongueOut`), plus pemetaan viseme suara (Oculus/Preston Blair/MPEG-4) & fallback VRM (`happy`, `angry`, `sad`, `relaxed`, `surprised`, `aa`, `ih`, `ou`, `ee`, `oh`, `blink`).
4. **Driver System Kompleks & RBF / PSD Pose-Space Deformation [A/B]:**
   - Ganti/lengkapi `PoseCorrectiveDriver` menjadi **General Property & Pose Driver Graph**:
     - Sumber variabel (`DriverVar`): `TransformChannel` (Loc/Rot/Scale + XYZ/Quat/Swing/Twist di ruang `World`/`Local`/`TransformSpace`), `RotationalDifference` antar 2 tulang, `Distance` antar 2 tulang, `SingleProperty` (custom rig property, IK/FK switch, slider UI).
     - Evaluator fungsi: `Linear/Polynomial`, `Expression` (sandbox parser matematika aman + fungsi `min/max/clamp/smoothstep/sin/cos/abs`), `FCurvePoints` (keyframe curve ramp), **`CombinationShape`** (perkalian/min beberapa shape key sekaligus untuk mencegah double-offset bibir+senyum), dan **`RbfCorrectiveSolver`** (interpolator *Radial Basis Function* atas kuaternion/sudut sendi 3-DOF bahu/pinggul untuk memicu beberapa *corrective shape keys* secara halus di segala arah!).
5. **GPU Morph / Export glTF 2.0 `targets` & Animasi Bobot [A]:**
   - Tambahkan dukungan ekspor **glTF 2.0 Morph Targets** (`mesh.primitives[i].targets` berisi `POSITION` & `NORMAL` sparse/dense accessors, `mesh.weights`, dan `animation.channels` jalur `"weights"`) di `export_arbitrary_rig_glb_bytes` (`rig_core_bridge.rs`) + `.vrm` blendshape binding.
   - Opsional efisiensi GPU: evaluasi *weighted morph targets* di vertex shader `render-gpu` sebelum/bersamaan skinning untuk scene banyak karakter agar tidak perlu kloning `PolyMesh` penuh setiap frame di CPU.
   - **Owner:** `core/rigging/src/shapekeys/`, `core/scene-core/src/bridges/rig_core_bridge.rs`, `core/scene-core/src/unified_scene/evaluation.rs`, dan `core/render-gpu`.
   - **Gate:** uji `Relative` chaining + `vgroup` split simetris kiri/kanan + `sculpt_corrective_in_pose` saat lengan diputar `90°` menghasilkan siluet persis target sculpt di pose tersebut; uji ekspor `.glb` ter-validasi memutar animasi `weights` morph + skinning serentak di viewer eksternal/glTF validator.

---

## §5. Add-on Auto-Rigging Modular Setara Rigify (Manusia, Hewan, Wajah & Kustom)

### Gap terverifikasi
Saat ini `core/rigging/src/core/anim/addon.rs` hanya mendefinisikan trait *lint & game-exporter*. Tidak ada sistem Metarig → 3-Tier Generator (`ORG`/`MCH`/`DEF` + `Ctrl` + `WGT-*`), tidak ada metarig manusia/hewan bawaan pada `RigSystem`, dan tidak ada komponen modular *limb/paw/spine/tail/tentacle/face/skin*.

### Kebutuhan lengkap
1. **Arsitektur Inti Generator Modular (`core/rigging/src/rigify/`) [B]:**
   - Pisahkan datablock **Metarig** (rantai tulang panduan + tag `rigify_type: String` + parameter JSON/typed `RigifyParams` + penugasan `BoneCollection` UI row & color set) dari **Generated Rig** (`RigSystem`).
   - Implementasikan mesin generator 8-stage (`Generator` + `RigComponent` trait setara `base_rig.py` & `generate.py`):
     `initialize` → `prepare_bones` (auto align X/Z roll!) → `generate_bones` (`ORG-*`, `MCH-*`, `DEF-*`, `Ctrl`, `root`) → `parent_bones` → `configure_bones` (locks, collections, custom widgets) → `preapply_bones` → `apply_bones` → `rig_bones` (constraints, IK, drivers, switch parent, Rig UI bindings) → `finalize`.
   - Wajib mendukung **Non-Destructive Regeneration**: saat user menggeser posisi tulang di Metarig (mis. mengubah tinggi karakter/panjang telinga hewan) lalu klik **Re-Generate Rig**, seluruh `RigSystem` direkonstruksi ulang sambil tetap mempertahankan UUID/binding ke `SkinBinding` `DEF-*` dan pose custom properti yang sudah ada!
2. **Katalog 10+ Komponen Rig Komposisional (Dapat Dicampur Bebas) [A/B]:**
   - **`limbs.arm` & `limbs.leg` & `limbs.super_limb`:** IK/FK seamless switch (`0.0..=1.0`), Pole Target vector otomatis, IK Stretch + Volume Toggle, Twist/Tweak B-Bone segments (jumlah segmen & Tweak tengah untuk kartun *rubber-hose*), **Foot Roll mekanisme lengkap** (`foot_spin`, `heel_pivot`, `toe_roll`, `rock_L/R`, dan pivot `heel` otomatis berdasar tulang `heel.02`), dan *Toggle FK/IK Limb Follow*.
   - **`limbs.paw` (`front_paw` & `rear_paw`):** rantai kaki hewan 3+ segmen (`thigh`→`shin`→`foot/hock`→`toe` + `heel`) untuk anjing, kucing, serigala, dan kuda (**digitigrade & unguligrade**), menjaga sudut pergelangan belakang (*hock*) secara otomatis dengan double-IK / heel2 control.
   - **`limbs.super_finger` & `limbs.super_palm`:** 1 kontrol master skala/rotasi mengepal jari (*scale Y curl* semua ruas phalanges) + Tweak per-ruas + penyebaran telapak tangan/cakar (*metacarpal fan*).
   - **`limbs.simple_tentacle` & `limbs.spline_tentacle`:** rantai fleksibel FK/IK/Stretch/Spline-IK dengan radius/skala meruncing untuk tentakel, belalai, telinga panjang, atau jubah/rambut ter-rig.
   - **`spines.super_spine` & `spines.basic_spine`:** kontrol `torso` (COG), kontrol `hips` & `chest` independen (putar pinggul tanpa memutar bahu), B-Bone & Tweak tulang belakang, dan opsi `pivot_pos` dinamis.
   - **`spines.super_head`:** kontrol leher mengikuti torso atau kepala (`neck_follow`, `head_follow` 0..1) tanpa putus.
   - **`spines.basic_tail`:** rantai ekor dengan `Follow` rotation, IK/FK, atau spring secondary target.
   - **`faces.super_face` + modular `face.{skin_eye,skin_jaw,basic_tongue}`:** rig kontrol wajah lengkap (mata aim master `eyes` + per-eye target, kelopak mata *eyelid auto-follow* pupil + blink slider, `jaw` master + `mouth_lock` tutup bibir rapat walau rahang membuka sedikit, sudut mulut, pipi, alis, cuping hidung, lidah 3-ruas, gigi atas/bawah, dan telinga) berbasis **`skin/` B-Bone nodes** (`skin_basic_chain`, `skin_stretchy_chain`, `skin_anchor`, `skin_glue`) untuk animasi wajah kartun/anime maupun semi-realistis [A/B].
   - **`basic.{super_copy,copy_chain,pivot,raw_copy}` & `experimental.super_chain`:** tulang prop/senjata/aksesoris bebas, kontrol pivot offset, atau pengikat jubah/sayap.
   - **Custom Feature Sets (`RigifyFeatureSet`):** arsitektur plugin/paket ekstensi agar komponen metarig kustom dari studio/user dapat didaftarkan ke `Rigify` engine tanpa memodifikasi kernel inti (`feature_set_list.py`), plus konverter massal **`convert_rotation_mode`** (`Quat ↔ Euler` menjaga kurva animasi eksisting setara `rot_mode.py`) serta **kontrak handshake Rigify ↔ Secondary Motion (`core/motion` spring/jiggle bones & XPBD hair/tail)** supaya ekor/telinga/rambut dapat diberi fisika dinamis pasca-IK/FK tanpa bertabrakan dengan `constraints.rs`.
3. **Katalog 8+ Metarig Preset Bawaan (Manusia & Hewan) [A]:**
   - `Human` (lengkap dengan jari, torso, dan `super_face` penuh), `BasicHuman` (tanpa jari/wajah detail, cepat untuk NPC/game), `BasicQuadruped`, `Cat` (kaki depan-belakang lentur + cakar + kumis/wajah), `Wolf` / Dog (moncong + ekor + paw belakang), `Horse` (kaki unguligrade panjang + leher melengkung + ekor), **`Bird`** (kaki unggas terbalik + leher panjang + **sayap berlapis bulu `wing`/`feathers`** + paruh/ekor), dan **`Shark` / Fish** (badan hidrodinamis + sirip dada/punggung/ekor + rahang).
   - Mendukung komposisi bebas (mis. *Griffin / Naga*: metarig kuadruped + 2 `limbs.arm` sayap burung + `spines.basic_tail` panjang + `faces.super_face`).
4. **Utilitas Wajib Rigify (SwitchParent, Widgets `WGT-*`, Rig UI & Auto-Snap) [A/C]:**
   - **`SwitchParent`:** registri global/lokal (`Root`, `Torso`, `Chest`, `Hips`, `Head`, `Shoulder`, prop tangan) yang otomatis memasang `Armature` constraint + kontrol dropdown space switch di UI tulang tangan/kepala/senjata/IK.
   - **Generator Custom Widget (`WGT-*`):** 25+ bentuk vektor/mesh wireframe siap pakai (`Circle`, `Sphere`, `Cube`, `Limb`, `Gear`, `Paw`, `Foot`, `Palm`, `RootArrows`, `Compass/Torso`, `Jaw`, `Eye`, `ArrowHead`, dkk.) berukuran adaptif berdasar panjang tulang.
   - **Panel Controls Rig UI otomatis:** setiap karakter hasil generate menampilkan panel UI dinamis berisi: toggle layer `BoneCollections` per baris semantik (`Face`, `Torso`, `Fingers`, `Arm.L IK/FK/Tweak`, `Leg.L IK/FK/Tweak`, `Root`), slider `IK ↔ FK Switch`, tombol **1-klik `Snap IK → FK` / `Snap FK → IK`** (+ bake keyframe lintas rentang frame), slider `SwitchParent` + bake transform, toggle stretch/follow, dan tombol **Bake Game Rig** (opsi flatten/strip `MCH` menjadi hierarki `DEF-*` murni untuk Unity/Unreal/Godot).
   - **Owner:** `core/rigging/src/rigify/` (`mod.rs`, `generator.rs`, `base_rig.rs`, `metarigs/*.rs`, `rigs/{limbs,spines,faces,skin,basic}/*.rs`, `widgets.rs`, `switch_parent.rs`).
   - **Gate:** generate penuh semua **8 metarig preset** tanpa error topologi; `DEF-*` bones berjumlah sesuai komponen dan `RigSystem::evaluate()` menghasilkan 0 NaN pada seluruh slider `IK/FK = 0.0`, `0.5`, `1.0`, `SwitchParent`, dan `FootRoll`; uji `Snap FK↔IK` memiliki error posisi ujung `< 1e-4 m`.

---

## §6. Pose Tools, Animation Keying, Retargeting & Motion Interop

### Gap terverifikasi
`RigSystem` memiliki `retarget_pose_from`/`retarget_clip_from` dan `apply_bone_poses`, tetapi belum punya Pose Library (termasuk mirror flip pose), Pose Slide/Breakdowner tools, Visual Keying / Bake Action, retargeting proporsi beda ukuran + *foot locking*, maupun Motion Path 3D.

### Kebutuhan lengkap
1. **Pose Library / Pose Assets [A/C]:**
   - Simpan snapshot pose tulang terpilih (termasuk properti kontrol custom & IK/FK switch + bobot Shape Key wajah dalam Pose ekspresi) sebagai datablock `PoseAsset`.
   - Operator terapkan penuh, **Blend Pose (`0%..100%` atau negatif `-50%..150%`)** hanya pada tulang yang diseleksi, dan **Flip/Apply Mirrored Pose** `.L` ↔ `.R`.
   - Operator transformasi pose cepat (`pose_transform.cc` / `pose_edit.cc`): `clear_pose_transforms`, `clear_user_transforms`, **`apply_visual_transform`**, **`apply_pose_as_rest_pose`** (beserta opsi recalc mesh skin rest), `copy_paste_pose` (biasa & X-flipped), dan `flip_quaternions`.
2. **Pose Breakdown & Animator Slide Tools (`core/motion` + `core/rigging`) [A/C]:**
   - *Pose Breakdowner* (interpolasi linear/quaternion antar keyframe sebelum & sesudah dengan overshoot `[-50%..150%]`), *Push Pose*, *Relax Pose*, *Blend with Rest Pose*, *Blend to Neighbor*, dan *Propagate Pose*.
3. **Visual Keying & Bake Action (`VisualKeying`) [A]:**
   - Operator untuk mengonversi hasil akhir constraint + IK + parent switching menjadi keyframe transform murni pada `DEF-*` / `Ctrl` bones (`Only Selected Bones`, `Visual Keying`, `Clear Constraints` opsional, rentang frame `[start..end]` dengan `step`) — wajib untuk export bersih dan transisi *space switching*.
4. **Retargeting Kelas Produksi (BVH, VRM, glTF, FBX) & Motion Paths [A/B]:**
   - Perluas `retarget_pose_from` & `retarget_clip_from`:
     - Pemetaan nama tulang otomatis (fuzzy matching VRM humanoid / Mixamo / Rigify / CMU BVH / UE Mannequin + tabel alias manual).
     - Kompensasi beda *rest-pose* (T-pose vs A-pose) memakai quaternion transformasi rest-pose `R_align = R_dst_rest * R_src_rest⁻¹`.
     - **Pelvis / Root Height Scaling** berdasar rasio panjang tungkai kaki (`dst_leg_len / src_leg_len`) agar kaki tidak melayang atau menembus lantai.
     - **IK Post-Pass Foot Pinning** (menggunakan solver IK §2 untuk mengunci telapak kaki di lantai pada fase kontak, memverifikasi dengan `max_foot_slide_mps` di `core/rigging/src/lint/`).
   - Hitung dan simpan **Motion Path** lintasan 3D `head`/`tail` tulang sepanjang rentang frame beserta penanda frame keyframe untuk ditampilkan di viewport `render-gpu`.
   - **Owner:** `core/rigging/src/core/{anim,graph}/`, `core/motion/src/core/timeline/`, `core/scene-core/src/`.
   - **Gate:** retarget BVH Mixamo manusia 1.80 m ke karakter chibi 1.20 m dan kuadruped kompatibel dengan *foot slide* `< 0.02 m/frame` serta pose rest A-pose → T-pose tanpa bahu tertekuk salah.

---

## §7. Authoring Interaktif di Viewport 3D Studio (Mode Armature, Pose & Weight Paint) `[C]`

### Gap terverifikasi
`RigStudioPanel.tsx` terikat pada `rig-film.json` 2D mannequin pin; `UnifiedCharacterStudioPanel.tsx` baru menggerakkan entitas objek utuh. Belum ada pemilihan/penggeseran tulang individu, drag IK/Pole handle, tampilan custom widget `WGT-*`, Weight Paint brush, atau panel Shape Key & Rigify di dalam viewport 3D.

### Kebutuhan lengkap
1. **Viewport Rig Overlay & Picking (`core/render-gpu` + `apps/`) [C]:**
   - Render tulang langsung di viewport 3D dengan mode pilihan (`Octahedral`, `Stick`, `B-Bone` bersegmen nyata, `Envelope` kapsul radius transparan, `Wire`, dan custom mesh widget `WGT-*` berwarna dari `BoneColor`), lengkap dengan toggle **In Front (X-Ray)** agar tulang tetap terlihat & dapat diklik di dalam mesh.
   - Raycast picking akurat ke tulang / widget untuk memilih single bone, `Shift`-multi-select, select hierarchy/connected, dan drag **Transform Gizmo** di ruang `Local` tulang maupun `World`/`Normal`/`Cursor`.
2. **Switch Mode Kerja Rigging di `UnifiedCharacterStudioPanel` [C]:**
   - **Edit Armature Mode:** drag `head`/`tail`/body tulang, set `roll`, toggle `X-Mirror`, extrude/subdivide/parent/symmetrize, edit B-Bone curvature.
   - **Pose Mode:** putar FK tulang, tarik target IK & Pole Target langsung di ruang 3D (live 60 FPS), dukung **Auto-IK** interaktif (tarik rantai tulang FK sementara sebagai rantai IK sepanjang rantai parent yang bebas diaktifkan/dimatikan), toggle **Rest vs Pose Position**, **Bone Selection Sets**, serta panel samping dinamis Rigify (`BoneCollections` visibility toggles, `IK/FK Switch`, tombol `Snap`, `SwitchParent`, `Pose Library` grid, dan slider `Pose Breakdowner`).
   - **Weight Paint Mode:** render mesh dengan shader heatmap vertex weight (`0.0 = biru → 0.5 = hijau → 1.0 = merah`, `0.0 exact = hitam/ungu opsional` agar mudah mendeteksi *stray zero weights*), klik tulang langsung untuk ganti vertex group aktif, dukungan **Vertex/Face Selection Mask** (membatasi area kuas/Bone Heat/Smooth), brush lingkaran di permukaan 3D (`Draw`, `Blur`, `Average`, `Smear`, `Gradient`) dgn `Sphere`/`Projected` falloff & `Backface Culling`, toggle **`Multi-Paint`**, `Auto-Normalize`, `Lock`, `Symmetry X`, inspector bobot per-vertex (`Copy`/`Prune`), dan panel **Weight Ops** (`Normalize All`, `Clean`, `Quantize`, `Levels`, `Mirror`, `Transfer Weights`, plus `Mask` modifier kulit di bawah pakaian).
3. **Panel Shape Keys & Drivers [C]:**
   - Daftar Shape Keys berurutan (atau **Shape Key Tree Folders**), slider nilai real-time (`min..max` bebas, bisa diketik negatif/overshoot), indikator `vgroup` mask, **Pin / Solo** preview, & `mute`/`lock`, tombol `+` / `New Shape from Mix` / `Join as Shapes` / `Duplicate` / `Make Basis` / `Blend from Shape` / `Mirror Shape Key` (Geom & Topo) / `Sculpt Corrective in Pose`, serta editor mini *Driver Setup* (pilih bone sumber/custom prop, axis/rotational diff/distance, curve points, kombinasi/RBF).
4. **Panel Metarig & Rigify Generator [C]:**
   - Menu *Add Armature -> Metarig* (`Human`, `Basic Human`, `Quadruped`, `Cat`, `Wolf`, `Horse`, `Bird`, `Shark`, atau *Rigify Building Block* per rantai), inspektor `rigify_type` + parameter komponen per tulang terpilih, dan tombol **`Generate Rig` / `Re-Generate Rig`** + **`Parent Mesh (Bone Heat / Geodesic Voxel / BBW / Envelopes)`**.
   - **Owner:** `apps/src/components/studio/`, `core/studio-host/src/studio/`, `core/scene-core/`, `core/render-gpu/`.
   - **Gate:** uji E2E Playwright di Studio (`UnifiedWorkstationPage`): tambah Human Metarig → klik `Generate Rig` → `Bind Mesh (Bone Heat)` → masuk Pose Mode → gerakkan kontrol `hand_ik.L` & ubah Shape Key `jawOpen` + klik `Snap IK->FK` dan verifikasi viewport canvas + koordinat bone hasil API berubah deterministik.

---

## §8. Integrasi Agent Runtime, `Rig-Pipe` (`aetheria_rig.gbnf`) & Kontrak Data LLM

### Gap terverifikasi
`grammar/aetheria_rig.gbnf` hanya punya 13 operasi dasar; `rig_studio` tool (`core/llm-runtime/src/tool/rig_studio/definition.rs`) hanya memaparkan parameter `rigScript` generik dan belum mengenal aksi rigging inspeksi/metarig/rigify/weight/shapekey yang terstruktur.

### Kebutuhan lengkap
1. **Perluasan Kompatibel `Rig-Pipe` & `grammar/aetheria_rig.gbnf` [A]:**
   - Pertahankan 13 operator yang sudah ada (`bone`, `chain`, `mirror`, `ik`, `aim`, `copy_rot`, `limit`, `ctrl`, `driver`, `pose`, `bind_rigid`, `bind_auto`, `bind_gvb`) tetap valid tanpa *breaking change*.
   - Tambahkan operator komposisional baru:
     - `bbone(bone, segments=..., curve_in=(...), curve_out=(...), roll1=..., roll2=...)`
     - `bone_props(bone, roll=..., connected=..., hinge=..., inherit_scale=..., deform=..., rot_mode=..., custom_prop=(...))`, `parent_to_bone(part=..., armature=..., bone=...)`, `apply_rest_pose(recalc_skin=...)`
     - `collection(name, bones=[...], row=..., color=...)` & `widget(bone, shape=..., scale=...)`
     - `symmetrize()`
     - `constraint(bone, kind=..., target=..., subtarget=..., owner_space=..., target_space=..., influence=..., ...)` (mencakup semua 25+ tipe baru termasuk `ik_pole`, `stretch_to`, `spline_ik`, `damped_track`, `locked_track`, `action`, `armature`, `shrinkwrap`, `floor`, `maintain_volume`)
     - `bind_heat(mesh=..., mirror=...)`, `bind_bbw(mesh=...)`, `bind_envelope(mesh=...)`, `transfer_weights(src=..., dst=..., mode=...)`, `weight_op(mesh=..., op="normalize_all|smooth|clean|quantize|levels|mirror|limit_total", subset=...)`, `skin_modifier(mesh=..., kind="corrective_smooth|mesh_deform|surface_deform|laplacian_deform|lattice|mask|weight_edit|weight_mix|weight_proximity", ...)`
     - `bake_twist(upper=..., target=..., count=...)`
     - `deform_mode(part=..., mode="lbs|dqs|cor")`
     - `shapekey_add(...)`, `shapekey_set(...)`, `shapekey_op(op="join_as_shapes|duplicate|make_basis|apply_to_basis|blend_from|retime|mirror", ...)`, `shapekey_driver(...)` (termasuk `rot_diff`, `distance`, `rbf`, `combination`), `shapekey_from_pose_sculpt(...)`
     - `metarig_preset(kind="human|basic_human|quadruped|cat|wolf|horse|bird|shark")`, `metarig_component(bone, rig_type=..., params=...)`, `rigify_generate(target_name=...)`
     - `snap_fk_to_ik(limb=...)` & `snap_ik_to_fk(limb=...)` & `switch_parent(ctrl=..., parent=..., frame=...)`
2. **Perluasan Tool `rig_studio` & Telemetry (`RigObservation`) [A]:**
   - Tambahkan laporan deterministik pada `RigObservation`: jumlah `DEF`/`ORG`/`MCH`/`Ctrl` bones, constraint count & cycle check, hasil `skin_quality()` (max vertex strain, collapsed regions, zero-weight vertex count), daftar shape keys aktif, dan status metarig/Rigify agar LLM bisa memverifikasi rig secara **0-halusinasi** sebelum merender video.
   - **Owner:** `core/rigging/src/lang/mod.rs`, `grammar/aetheria_rig.gbnf`, `core/llm-runtime/src/tool/rig_studio/`, `core/scene-core/`.
   - **Gate:** validasi GBNF parser menolak sintaks tidak sah dan menerima seluruh skrip Rigify human/quadruped/face + driver + `bind_heat` + `deform_mode(cor)` secara deterministik.

---

## §9. Export Produksi (`.glb` / `.vrm` / Game Engine Bake / Motion Sync)

### Gap terverifikasi
`export_arbitrary_rig_glb_bytes` mengekspor skeleton + skin + skeletal clip, tetapi belum menulis glTF Morph Targets (`targets`) & animasi `weights`, belum punya opsi `Bake Game Rig` (memangkas `ORG`/`MCH`/constraint Rigify ke tulang `DEF-*` bersih + `bake_twist_bones` + `limit_total(4)`), dan belum mendukung ekspor **VRM 0.x / 1.0** metadata penuh.

### Kebutuhan lengkap
1. **Export glTF 2.0 Lengkap (Skin + Morph Targets + Animasi Gabungan) [A]:**
   - Tulis array `targets` pada `primitive` (delta `POSITION` dan delta `NORMAL`) beserta `weights` default dan *animation sampler/channel* `"weights"` saat `ShapeKeyBank` memiliki key aktif/beranimasi.
   - Pastikan evaluasi scene sebelum ekspor mendukung pembakaran `pose` constraint/IK/driver/B-Bone ke animasi tulang per keyframe (`bake_visual_keyframes`) agar karakter terlihat identik di Blender, Godot, Unity, Unreal, maupun browser Three.js.
2. **Game-Engine Friendly Export Mode (`Bake Deform Rig`) [A]:**
   - Satu tombol / opsi export untuk menghasilkan rig export ramping: ubah rantai B-Bone menjadi segmen tulang `DEF-*` atau `twist` terpisah, jalankan `limit_total(4)` + `normalize_all`, buang tulang `MCH-*`/`ORG-*`/`WGT-*`, pertahankan tulang akar + humanoid bone map bersih.
3. **Interoperabilitas VRM 1.0 & BVH [A]:**
   - Dukung ekspor & impor penuh ekspresi VRM + humanoid bone mapping + spring bone sekunder (`core/motion` / `core/rigging`), serta ekspor clip pose `RigSystem` ke `.bvh` selain impor `.bvh`.
   - **Owner:** `core/scene-core/src/bridges/rig_core_bridge.rs`, `core/rigging/src/`.
   - **Gate:** file `.glb` hasil ekspor Rigify Human + 52 ARKit blendshapes + animasi jalan lolos validator glTF 2.0 resmi (`gltf-validator` 0 error) dan saat dimuat ulang ke Aetheria/Blender mempertahankan pose & ekspresi wajah yang identik.

---

## §10. Ringkasan Cakupan & Peta Pemilik

| Area | Owner Utama (`AGENTS.md` & `docs/RIG.md`) | File Kritis yang Tersentuh Nantinya |
|---|---|---|
| Core Armature, B-Bone, Collection, Symmetry | `core/rigging` | `core/graph/skeleton.rs`, `core/graph/bbone.rs`, `core/graph/symmetry.rs` |
| 25+ Constraints, IK Pole/Stretch, iTaSC/SDLS, Spline IK | `core/rigging` | `core/drivers/constraints.rs` (dipecah per keluarga), `solve/{ik_2bone,ik_sdls,spline_ik,whole_body_ik}.rs` |
| Bone Heat, BBW, CoR Bridge, DQS Scale, Transfer Weights, Secondary Deformers | `core/rigging`, `core/scene-core` | `bind/{bone_heat,bbw,envelope,transfer,twist}.rs`, `core/deform/{gvb,skinning,weight_ops,deformers}.rs`, `rig_core_bridge.rs` |
| Shape Keys (Relative/Absolute/VGroup/Corrective), ARKit 52, Driver Graph / RBF | `core/rigging`, `core/scene-core`, `core/render-gpu` | `shapekeys/{mod,arkit,driver,rbf,sculpt_corrective}.rs`, `evaluation.rs`, `rig_core_bridge.rs` |
| Rigify Modular Engine, 8 Metarigs, 25+ Components, Widgets, SwitchParent | `core/rigging` | `rigify/{mod,generator,base_rig,switch_parent,widgets}.rs`, `rigify/{metarigs,rigs}/*.rs` |
| Pose Library, Breakdowner, Visual Bake, Retargeting | `core/rigging`, `core/motion` | `core/anim/{pose_lib,pose_slide,visual_bake}.rs`, `core/graph/retarget.rs` |
| Rig-Pipe GBNF, Tool LLM & UI Viewport Studio (Edit/Pose/Weight Paint) | `core/rigging`, `core/llm-runtime`, `core/studio-host`, `core/render-gpu`, `apps/` | `lang/mod.rs`, `grammar/aetheria_rig.gbnf`, `tool/rig_studio/`, `apps/src/components/studio/` |

---

## §11. Urutan Pengerjaan (Fase Eksekusi Terukur)

Untuk menjaga aturan 1 fokus per batch (`AGENTS.md` §2) dan tidak merusak stabilitas `RigSystem`:

1. **Fase A — Tutup Kabel Terputus & Perbaikan Skinning/Deformer Dasar:**
   - Hubungkan `DeformMode::Cor`, `bake_twist_bones`, `solve_two_bone_ik`, `solve_sdls_ik`, `solve_whole_body_ik`, dan `limit_total`/`normalize_all` ke `RigSystem` dan `rig_core_bridge.rs`.
   - Implementasikan **Bone Heat (`SkinMethod::BoneHeat`)** sejati (cotangent Laplacian + ray BVH), **BBW (`SkinMethod::Bbw`)**, **Transfer Weights**, dan **DQS + scale/shear correction**.
   - Lengkapi **ekspor glTF Morph Targets (`targets` + `weights`)** di `rig_core_bridge.rs`.
2. **Fase B — Tulang Lengkap, B-Bone, 25+ Constraint & Solvers:**
   - Tambah `roll`, `connected`, `hinge`, 6 `InheritScaleMode`, `BoneCollection`, `BoneColor`, `symmetrize_skeleton`, dan **B-Bone spline**.
   - Implementasikan constraint lengkap (`DampedTrack`, `LockedTrack`, `TrackTo`, `CopyLocation`, `CopyScale`, `StretchTo`, `MaintainVolume`, `Transformation`, `Action`, `Armature`, `Floor`, `LimitDistance`, `LimitScale`, `ClampTo`, `Shrinkwrap`, `FollowPath`, `Pivot`, `SplineIK`) dengan 5 Transform Space + **Pole Target IK & IK Stretch** + **Dynamic `SwitchParent`**.
3. **Fase C — Shape Keys Penuh, ARKit 52, Driver/RBF & Secondary Deformers:**
   - Perluas `ShapeKeyBank` (slider bebas, `vgroup` mask, `relative` chaining, `Absolute` 4-spline, `ARKIT_52`, *Combination* + *RBF/PSD* drivers, *Sculpt Corrective in Pose*).
   - Tambah post-armature & weight modifier: `VertexWeightEdit`/`Mix`/`Proximity`, `Mask`, `CorrectiveSmooth`, `MeshDeform`, `SurfaceDeform`, `LaplacianDeform`, dan `Lattice`.
4. **Fase D — Mesin Rigify Lengkap, Pose Tools, `Rig-Pipe` & Viewport UI:**
   - Bangun `core/rigging/src/rigify/` (`Generator` 8-stage + `ORG`/`MCH`/`DEF`/`WGT-*` + 8 metarig preset Human/BasicHuman/Quadruped/Cat/Wolf/Horse/Bird/Shark + seluruh komponen `limbs`/`spines`/`faces`/`skin`/`basic` + non-destructive regenerate + FK/IK snap lengkap).
   - Bangun Pose Library, Breakdowner, Visual Keying Bake, Retargeting skala + foot-lock, ekspansi `aetheria_rig.gbnf` + `rig_studio`, serta integrasi mode **Armature Edit**, **Pose Mode** (picking tulang, IK/Pole drag, Rigify sidebar), **Weight Paint Heatmap**, dan **Shape Key Editor** ke viewport 3D Studio.

---

## §12. Non-Goals (Yang Sengaja Dikeluarkan)

- Tidak membangun ulang UI desktop identik 1-per-1 dengan Blender Properties/Outliner (seperti panel `N`-menu Python scripting bebas milik Rigify); seluruh fitur diakses lewat panel bersih Studio Aetheria dan `Rig-Pipe` / JSON IR.
- Tidak meniru Python `exec/eval` driver atau Blender C-API addons `.py`; seluruh driver dan modul rig tetap berjalan di Rust deterministik agar aman, cepat, dan bisa dipakai headless oleh server/agent.
- Tidak memindahkan logika fisika kain/rambut XPBD atau simulasi ragdoll ke dalam `core/rigging` luar batasnya — fisika simulasi dinamis tetap berkoordinasi penuh dengan `core/motion` per [`docs/MOTION.md`](docs/MOTION.md) & [`docs/RIG.md`](docs/RIG.md).
- Tidak mencampur math skinning/IK ke dalam `core/render-gpu` — `core/render-gpu` tetap *pure leaf* untuk menggambar mesh terdeformasi, widget tulang, Motion Path, dan heatmap bobot.

---

## §13. Cara Verifikasi (Gate Penutup Sebelum Klaim Setara)

1. **Test Unit & Oracle Numerik (`cargo test -p rigging` & `-p scene-core`):**
   - Uji `BoneHeat` vs `GVB` vs `BBW` pada karakter T-pose lengan rapat & kaki rapat (verifikasi bebas *weight bleed* antar anggota tubuh).
   - Uji setiap dari 25+ constraint, 6 `InheritScaleMode`, B-Bone 8-segmen, `SplineIK`, Pole-Target IK, dan `WholeBodySDLS` terhadap *oracle pose* dari skrip referensi Blender.
   - Uji `ShapeKeyBank` (relative chaining, negative slider `-0.5`, overshoot `1.5`, `vgroup` mask, `Absolute` Catmull-Rom, `sculpt_corrective_in_pose`, dan `RbfCorrectiveSolver`).
2. **Uji Metarig & Rigify Generator + Game Export:**
   - Generate ulang seluruh **8 metarig preset** (Human, BasicHuman, Quadruped, Cat, Wolf, Horse, Bird, Shark) + campuran kustom (makhluk bersayap+ekor), jalankan tes pose ekstrem + `Snap FK↔IK` + `SwitchParent`, lalu cek nol warning di `lint_rig_and_clip`.
   - Uji ekspor `.glb` (termasuk `Bake Game Rig` + Morph Targets ARKit 52 + animasi) lewat validator glTF 2.0 dan re-import.
3. **Uji Paritas Visual & Studio E2E:**
   - Uji visual deformasi sendi (siku `145°`, bahu angkat `160°`, lutut jongkok) pada LBS+Twist vs DQS+ScaleFix vs CoR vs `CorrectiveSmooth`.
   - Uji E2E Playwright di Studio (`UnifiedWorkstationPage`): generate metarig → bind Bone Heat → Pose tulang IK/FK → Weight Paint brush → atur Shape Key ekspresi → render video tanpa error maupun artefak.
