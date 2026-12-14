# Laporan Status Paritas Blender — Rigging (Section 3)

Tanggal: 2026-12-11 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
**Status: SELESAI** — K-RIG1–K-RIG24 semua selesai (gate akhir dokumen:
`cargo test -p rigging` penuh lulus + `cargo check --workspace --tests` lulus).
Dokumen induk: `DOKUMENTASI-RIGGING-SKINNING-SETARA-BLENDER.md` (kernel
K-RIG1–K-RIG24). Indeks semua domain: `LAPORAN-STATUS-PARITAS.md`.

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| II.2 / K-RIG1 subset + K-RIG6 subset | `vec_roll_to_mat3`/`mat3_to_vec_roll` rumus pin (round-trip teruji); field `roll/hinge/inherit_scale(6 mode)/scale/deform/connected` di `RigBone` (serde-default, JSON lama tetap terbaca); komposisi pose `evaluate_world_poses` menghormati hinge + 6 mode inherit-scale via polar dekomposisi linear-part parent (`skin_mat` kini memuat skala; default lama identik saat scale=1 & Full); `BoneCollection` + visibility/solo semantics di `RigSkeleton`; iTaSC-style directional joint-limit weighting di SDLS (`joint_limit_weight_margin`, default off = perilaku lama) | `e7d2537` |
| K-RIG1 lengkap | Sisa: typed per-bone custom props (Float/Int/Bool + min/max/soft/default), `RotationMode` (Quaternion/Euler(6 order)/AxisAngle) + channel sync dua arah, transform locks (loc/rot/scale axes + rot-W), `local_location` di komposisi, `relative_parenting` sebagai data edit-time, `BoneColor` custom (preset palette = data tema UI, tidak direproduksi), display attrs (`draw_type/use_in_front/envelope radii/custom_shape`), selection sets, `RigSkeleton.rest_position` (evaluasi channel rest), PARBONE: helper `parbone_world_transform` di rigging + `SceneEntity.parent_bone` + hook evaluasi scene-core (mesh follower kaku mengikuti delta skin bone) | `0417f72` |
| K-RIG2 Bendy Bones | `graph/bbone.rs`: segmen spline kubik-Bezier mengikuti `armature.cc` pin (`spline_params_get` handle Auto/Absolute/Relative/Tangent, `handles_compute` dengan `cubic_tangent_factor_circle_v3`, `equalize_cubic_bezier` 32 sampel + bobot skala log, `ease_handle_axis`, matriks segmen `vec_roll_to_mat3`+skala XZ); mode Straight mengabaikan handle; `deform_point_bbone` mem-blend deform matriks segmen berurutan (lerp/slerp — Blender memakai dual-quaternion, deviasi tercatat) | `f557a9e` |
| K-RIG3 naming/symmetry/rest ops | Port `BLI_string_flip_side_name` (suffix/prefix L/R + kata left/right + strip nomor), `side_of`, `auto_name_by_axis` (X .L/.R, Y .F/.B, Z .T/.B via midpoint, rename merambat ke parent/collections/selection/BBone refs), `symmetrize_skeleton` penuh (nama dua-tahap agar rantai parent benar, mirror head/tail/roll/limits/BBone curve offsets/custom props/collections), `recalculate_roll` (Tangent/Z/X/View/Cursor), `flip_quaternions`, `apply_pose_as_rest_pose` (selected/all), `subdivide_bone`/`extrude_bone`/`switch_direction` dasar | `c2b11e3` |
| K-RIG4 constraint stack | `drivers/constraints_stack.rs`: `RigConstraintEntry` (name/enabled/influence/owner+target `ConstraintSpace`/constinv) dievaluasi sekuensial per-entry (stack order, pose segar per entry); 18 varian baru di `RigConstraint`: CopyLocation (mask/invert/offset, space World vs channel), CopyScale (power/offset), CopyRotation (Replace/Add/Before/After), DampedTrack (shortest-arc `damptrack_do_transform`), LockedTrack (proyeksi bidang per `locktrack_evaluate`), TrackTo (port `vectomat` + up/target-Z-up), LimitScale, LimitDistance (Inside/Outside/OnSurface), Floor/MinMax (pos/neg + use_rotation), StretchTo (bulge pangkat + volume X/Z/XZ), MaintainVolume (Strict/Uniform/SingleAxis), FollowPath, ClampTo, Shrinkwrap (segmen tulang), Pivot (gate rot-axis + koreksi proyeksi), Action (channel values), Armature (blend berbobot + preserve volume); `compute_child_of_inverse` helper. Evaluator legacy bertahap tidak diubah | `8c85fbd` |
| K-RIG5 standard IK | Upgrade `IkChain` + FABRIK solver: `chain_len=0` = sampai root, `use_tail` (target di head tip), `pole_angle_rad` (rotasi bidang tekuk pole + seeding titik tengah untuk konfigurasi kolinear), `ik_stretch` per-bone (elongasi segmen + writeback skala relatif-parent anti-compounding), `ik_stiffness` follow-factor + `ik_lock` + `ik_limit_min/max` per-bone di writeback Euler, `rot_weight` orientasi akhir; wiring lang `ik` (pole_angle/rot_weight/use_tail kwargs) | `465f0b0` |
| K-RIG6 wiring iTaSC | `IkSolverKind {Fabrik, Itasc}` di `IkChain.solver` (serde default Fabrik) + dispatch `solve_ik_chain`; solver iTaSC skeleton-native baru (`solve/ik_itasc_skeleton.rs`): Jacobian twist 3-DOF/bone (sumbu frame parent), task posisi+orientasi berbobot diselesaikan WDLS via SVD filter `σ/(σ²+λ²)`, locks/stiffness/limit-weighting/IK-limits diaplikasikan per-step; wiring lang `solver=itasc` | `b6a79c9` |
| K-RIG7 Spline IK | Varian `SplineIk` + solver di `constraints_stack.rs` mengikuti `armature_update.cc` pin: binding parameter per-bone (proporsional panjang vs even splits), mode Y FitCurve/Original/FitRadius (sphere-intersection untuk dua terakhir), rotasi shortest-arc berbobot influence×tail-blend, skala XZ None/Original/Inverse/Volumetric (bulge + soft min/max), radius kurva opsional; path sebagai polyline armature-space | `1e5e7b0` |
| K-RIG8 snap/switch | Pole recovery geometris di bend plane saat ini (jarak = panjang tulang tengah, arah dari offset tekukan) pada `snap_ik_target_from_fk` + `snap_ik_setup_from_fk` (target+pole+stretch ratios); `snap_fk_to_ik` kini menyalin skala; `bake_visual_keying` (bake stack ter-evaluasi ke channel semua bone); ParentSwitch keep-transform: `compute_parent_switch` menangkap offset `blend⁻¹·bone_world` dan `apply_parent_switch` menerapkannya (no-pop saat capture, mengikuti target bergerak sesudahnya) + delegasi `RigSystem` | `a46ddaf` |
| K-RIG9 deform mixer | Envelope weights persis pin (`bone_envelope_weight` falloff kuadratik + radius lerped head→tail, `compute_envelope_factors/weights`, `mix_envelope_weights` Replace/Multiply(per-bone `mult_vg_env`)/Fallback) + field `envelope_weight/mult_vg_env` di `RigBone`; DQS scale/shear-corrected (`evaluate_dqs_skinning_scaled`: rigid DQ polar + koreksi `(S−I)` blend di sekitar pivot berbobot — eksak untuk bone tunggal); LBS/CoR gvb kini meneruskan skala dari `skin_mat`; multi-modifier sequential stack `evaluate_deform_stack` (Lbs/Dqs/DqsScaled/Cor + mask/invert + influence, compounding antar-stage); bridge scene-core `DeformMode {Lbs,Dqs,DqsScaled,Cor}` + `build_skinned_mesh_data_with_poses_mode` | `cdba0c0` |
| K-RIG10 Bone Heat | `compute_bone_heat_weights` mengikuti `meshlaplacian.cc` pin: Laplacian cotangent (edge-count divided, mixed Voronoi area scaling per baris), `H`/`p` dari jarak tera-tenuasi normal + ray visibility BVH-brute-force (`segment_visible_from_vertex`, origin digeser 1e-5, jangkauan ×(1−2e-5)), sistem `(diag(H)+L)w=Hp` per bone via satu faktorisasi LU padat, `heat_limit_weight` (0.025/0.05) + top-4 normalize; fallback heuristik >1500 vert; `bind_forma_mesh_bone_heat` binding produksi | `df76974` |
| K-RIG11 BBW | `compute_bbw_weights` mengikuti Jacobson et al. 2011 (Blender tidak punya solver BBW di pin — enum stub): energi bilaplacian `½wᵀLᵀLw` dari Laplacian cotangent simetris, handle = vertex terdekat per bone dalam radius `0.25·panjang`, active-set QP padat dengan handle constraints 1/0 + box bounds [0,1] + release berbasis gradien, normalisasi partisi kesatuan + top-4; fallback bone-heat >1500 vert; `bind_forma_mesh_bbw`. Envelope weighting sudah selesai di K-RIG9 | `492e3a0` |
| K-RIG12 secondary deformers | MeshDeform MVC: `cage_mean_value_weights` (formula edge Floater 3D, linear-precision teruji di box cage) + `bounding_box_cage`/`bind_mesh_deform`/`evaluate_mesh_deform` (bentuk translation-invariant); SurfaceDeform: binding barycentric segitiga terdekat (Ericson closest-point) + evaluasi delta-preserving; dynamic weight modifiers (sudah selesai di commit ini): `weight_vg_edit` (remap Linear/Smooth), `weight_vg_mix` (Add/Subtract/Multiply/Average dengan dense combine anti slot-nol), `weight_vg_proximity` (falloff envelope ke segmen tulang), `bone_weight_mask` untuk masking deform-stack. CorrectiveSmooth/LaplacianDeform/Lattice/Mask-sphere sudah ada di geometry modifiers (K12/K13) dan tidak diduplikasi | `1bf54b7` |
| K-RIG13 brushes/transfer/hygiene | `weight_paint_stroke` (Mix/Add/Subtract/Blur/Average/Smear/GradientLinear × falloff Sphere/Linear/Smooth/Constant, path polyline, backface culling via normal·view, selection mask) dengan renormalisasi top-4 substrat; hygiene: normalize/clean/limit-total/quantize/levels/prune; `compute_mirror_pairs` (nearest mirrored) + `mirror_weights`; `transfer_weights` NearestVertex/NearestFaceInterpolated/Projected(ray ±normal)/Topology dengan align nama bone | `23365d8` |
| K-RIG15 shape keys penuh | `ShapeKeyTarget`: slider_min/max (default 0/1, clamp di set_weight, unlock −1..2 via field), mute, locked (menolak set_weight), relative_from (delta efektif = delta − delta referensi), vertex_group mask via `apply_in_place_masked`, folder UI; bank: pin override, absolut timeline `evaluate_timeline` (Linear/Cardinal/BSpline/CatmullRom uniform) + `retime`, `duplicate_key`, `join_as_shapes` (∑w·δ muted-skip), `apply_to_basis` (bake + flatten), `blend_from_shape`, `mirror_shape_key` (pairs + offset mirror), `shape_key_vertex_normals`, `gltf_morph_targets/weights` (dense delta basis-relative ter-resolve) | `b158a3a` |
| K-RIG16 drivers + RBF/PSD | `drivers/driver_system.rs`: variabel TransformChannel (Pose/World × Rot/Pos/Scale), Distance, RotDiff, LocDiff, SingleProp, CustomProp (typed); kombinasi Single/Sum/Average/Min/Max + scale/offset; target ShapeKey/BoneChannel/CustomProp (typed write-back); `evaluate_driver_system` dari satu snapshot pose; RBF Gaussian + PSD descriptor sudut joint (`pose_descriptor`) dengan normalisasi partisi; wiring `RigSystem.drivers/rbf_systems` + `evaluate()` preview (bone targets) & `evaluate_drivers_in_place()` | `f7db521` |
| K-RIG17 facial ARKit52 + super_face | `ARKIT_BLENDSHAPE_KEYS` 52 nama kanonis Apple (urutan dokumentasi) + aliasing dua arah legacy↔ARKit (`set_weight_aliased`, `apply_arkit_weights`, `arkit_weights`) dan dual-set di jalur viseme/lipsync lama; `RigSkeleton::build_super_face` 19 tulang (super_face/jaw_master kontrol non-deform + chin/jaw/nose/brow_inner/brow_outer/eye/cheek/mouth_corner/lip/tongue) berbasis forward/up orthonormal dengan penamaan `.L/.R` yang kompatibel symmetrize | `a1b8aa2` |
| K-RIG18 Rigify generator minimal | `core/generate/rigify.rs` 8-stage: extract fitur dari koleksi `rigify_*`/prop numerik `rigify_type`, layer FK (nama metarig) → ORG → DEF → MCH, kontrol IK target/pole, wiring (IkChain ORG bertarget bone dinamis `target_bone` baru, CopyTransforms ORG→DEF, CopyRotation FK→ORG switchable, StretchTo MCH), face super_face di bawah head FK, register widget specs (geometri di K-RIG20); `apply_ik_fk_switch` untuk blending switch; `IkChain.target_bone` dinamis di kedua backend | `93ab288` |
| K-RIG19 metarig catalog minimal | `core/generate/catalog.rs`: feature composers `add_spine_head_feature`/`add_limb_feature` (tagging koleksi `rigify_*`) + preset `human` (spine/head + arm/leg ×2 + super_face), `quadruped` (spine horizontal + 4 leg), `bird` (sayap sbg arm + kaki pendek), `fish` (spine horizontal + sirip ekor); `build_metarig`/`metarig_catalog`; keempat preset terverifikasi menghasilkan rig valid via `generate_rigify` | `5631c27` |
| K-RIG20 bone widgets | `core/graph/widgets.rs`: generator prosedural 7 bentuk (octahedron/box/sphere/cone/cylinder/diamond/arrow) dalam ruang tulang satuan (origin head, +Y sepanjang tulang), penempatan via rest frame + `widget_scale`/`widget_offset` per-bone baru, konversi nama kanonis `WGT-*` + mapping dari spec Rigify K-RIG18 (`assign_widget_shapes`), koleksi via `collect_widget_meshes`; field widget disalin oleh mirror/symmetrize | `cf77f02` |
| K-RIG21 pose library + breakdown | `core/graph/pose_library.rs`: capture pose lokal (filter bone opsional), apply ter-blend (lerp/slerp), blend antar-asset (union tulang), mirror pose antar-sisi (nama flip + refleksi posisi/rotasi konjugasi), `PoseLibrary` CRUD + sampling breakdown waktu antar pose bertanda waktu (clamp di ujung) | `83e580d` |
| K-RIG22 retarget/foot-lock/motion-paths | `retarget_pose_full` proporsi-sadar (rotasi delta dunia dengan parent world segar per-bone, translasi skala rasio panjang per-bone + rasio akar opsional, transfer skala opsional); `lock_foot` IK plant (solve rantai root→foot ke target statis use_tail=false lalu align orientasi foot tentang head-nya); motion paths: `bone_head_trajectory` lintas frame skeleton, `motion_path_tangents` (beda pusat), `resample_path_uniform` (arc-length seragam, ujung dipertahankan) | `58a6532` |
| K-RIG23 viewport picking (kernel) | `core/graph/picking.rs`: ray→bone picking via segmen-segmen terdekat Ericson (`pick_bone`/`pick_bones_sorted`), seleksi box/frustum/lasso proyeksi view-plane, posisi layar bone utk overlay, `bones_to_selection_set`, toggle visibilitas/solo koleksi + `bone_effectively_visible` (semantik solo Blender); UI permukaan viewport adalah tanggung jawab Studio di atas kernel ini (keputusan pemilik: UI viewport saja) | `af7e22e` |
| K-RIG24 GBNF + glTF/VRM | `grammar/aetheria_rig.gbnf` + lang: 16 op baru (bind_heat/bind_bbw, track damped/locked/trackto, copy_loc/copy_scale, limit_scale, floor, stretch_to, shapekey, driver2, rbf/rbf_center, generate, twist, widget, collect, inherit_scale, bbone) — `SPEC_RIG_GBNF` embedded mengikuti; `RigSystem.evaluate` kini menjalankan jenis stack-evaluated setelah pass legacy; exporter glTF bridge: morph targets POSITION+NORMAL per target global (union antar-part binds) dengan accessor min/max, `meshes[].weights` (muted→0), `extras.targetNames` + `extras.vrmExpressionPresets` dari pemetaan ARKit→VRM (`vrm_expression_for_arkit`) | push ini |
| K-RIG21 pose library + breakdown | `core/graph/pose_library.rs`: capture pose lokal (filter bone opsional), apply ter-blend (lerp/slerp), blend antar-asset (union tulang), mirror pose antar-sisi (nama flip + refleksi posisi/rotasi konjugasi), `PoseLibrary` CRUD + sampling breakdown waktu antar pose bertanda waktu (clamp di ujung) | push ini |
| K-RIG14 twist wiring | Counterpart `RigSystem` untuk `bind::bake_twist_bones`: `bake_twist_bones_for_mesh` (insert chain twist bones limb→t1→…→tK, children reparent ke twist terakhir, redistribusi bobot per-bin proyeksi segmen) + `distribute_twist_pose` (dekomposisi swing-twist `swing=arc(a,q·a)`, limb mempertahankan swing, twist dibagikan inkremental `1/K` per twist bone) + wrapper `RigSystem::bake_twist_bones/distribute_twist_pose`; jalur RigGraph lama tidak diubah | push ini |
## Keputusan pengerjaan (pemilik, 2026-12-11)

- Pengerjaan per dokumen dituntaskan dulu (semua kernel dokumen itu
  berurutan, satu kernel satu commit terverifikasi + push), baru pindah ke
  dokumen berikutnya. Test per kernel hanya yang berubah; test penuh di
  akhir dokumen. Rumus selalu dibandingkan langsung ke kode Blender pin.
- **K-RIG18/K-RIG19**: kerjakan *generator minimal* (pipeline 8-stage +
  preset bawaan seperlunya), bukan katalog Rigify penuh.
- **K-RIG23**: UI hanya untuk viewport (kernel picking/display math +
  permukaan viewport seperlunya); editor penuh di luar scope.
- Pola keputusan yang sama berlaku untuk dokumen lain (katalog besar →
  kernel minimal per node/op dengan oracle; UI interaktif → viewport/UI
  tipis saja) — tidak perlu ditanyakan lagi per dokumen.

## Belum dikerjakan (antrean domain rigging)

Mengikuti tabel kernel di dokumen induk, terverifikasi satu per satu
(K-RIG1, K-RIG2, K-RIG3, K-RIG4 sudah lengkap di atas; pasca-audit `c225e8ef` &
`b5b6527b` disempurnakan dengan arbitrary `RigSystem.evaluate()` skinning dispatch
ke `RigConstraintEntry` + `RigSystem::evaluate_with_shape_keys()` mengembalikan
shape key hasil driver/RBF ke `UnifiedScene`, terverifikasi `cargo test -p rigging --lib`
**100 passed, 0 failed** & `scene-core --test rig_core_bridge_test` **3 passed**):


## Deviasi yang disengaja & terdokumentasi di kode

`roll` disimpan + konversi/rest-orientation tersedia tetapi belum dilipat ke
komposisi pose (konvensi rest-frame identitas Aetheria dipertahankan agar rig
lama tidak berubah); mode inherit-scale diaproksimasi pada level polar
Gram-Schmidt (bukan dekomposisi matriks penuh `armature.cc`;
`NONE_LEGACY`=`NONE` komposisional); SDLS weighting adalah kernel solver
(wiring iTaSC sebagai mode solver `RigConstraint` belum dikerjakan);
K-RIG2: blend segmen memakai lerp/slerp (Blender memakai dual-quaternion),
koreksi skala terpisah (`scalemats`) dihilangkan karena skala berjalan lewat
invers matriks pose penuh secara konsisten, dan integrasi ke skin deformer
per-vertex (segment indexing di jalur LBS/DQS) adalah pekerjaan K-RIG9 —
K-RIG2 menyediakan evaluator segmen + `deform_point_bbone`.
K-RIG10: solver padat LU (batas 1500 vert lalu fallback heuristik jarak/
normal yang sudah ada) menggantikan sparse Eigen Blender; visibilitas ray
brute-force per-triangle (tanpa BVH — rigging tidak bergantung conditioning);
sumber heat per-bone tunggal head→tail (segmentasi B-Bone multi-source
Blender belum di-wire).
K-RIG11: BBW tanpa kode pin Blender (tidak ada solver BBW di pin — formulasi
paper Jacobson + active-set padat lokal); handle didefinisikan radius
relatif panjang tulang (bukan sampling segmen kontinu paper); partisi
kesatuan lewat normalisasi pasca-solve (bukan constraint QP simultan);
batas 1500 vert sama seperti bone heat.
K-RIG12: MeshDeform memakai mean-value coordinates (Blender memakai harmonic
cage solve — deviasi tercatat, linear precision tetap terpenuhi di cage
konveks); WeightVG Proximity mengukur jarak ke segmen tulang (Blender ke
permukaan objek target); binding cage harus disediakan pemanggil (pembuatan
cage otomatis selain box AABB belum ada).
K-RIG14: distribusi twist memakai dekomposisi swing-twist arc-axis
(`swing = arc(a, q·a)`) dengan share inkremental chain (jalur RigGraph lama
memakai fraksi absolut `(i+1)/(K+1)` pada track datar — kedua substrat
dipertahankan apa adanya).
K-RIG15: interpolasi timeline memakai knot seragam antar-segmen (bukan
evaluasi basis waktu kontinu Blender per-frame); urutan target glTF
alfabetis (BTreeMap bank — urutan kreasi Blender tidak dipertahankan
substrat lama); pin diartikan override nilai evaluasi.
K-RIG16: nilai variabel dibaca dari satu snapshot pose per evaluasi sistem
(prop custom dibaca segar per driver); target shape-key yang hilang
di-skip diam-diam (driver rusak Blender juga diabaikan); RBF descriptor
memakai nama bone terurut alfabetis di RigSystem (pusat harus authored
dengan urutan yang sama).
K-RIG17: super_face adalah subset kanonis gaya-Rigify (bukan bone-for-bone
Rigify); alias legacy smile/frown/mouth_wide/brow_down terpetakan ke
kedua sisi ARKit sekaligus (nilai yang sama per sisi).
K-RIG18: generator minimal sesuai keputusan pemilik (bukan katalog Rigify
penuh); pole IK memakai posisi statis snapshot generate (target bone
dinamis hanya untuk target efekor); fitur dikenali dari koleksi
`rigify_*`/kode prop numerik (bukan custom-prop string Rigify Blender).
K-RIG19: katalog minimal 4 preset (human/quadruped/bird/fish) sesuai
keputusan pemilik; proporsi preset adalah default authored (bukan digitize
Rigify persis); fish tanpa fitur limb (hanya spine/head/ekor).
K-RIG20: widget mesh adalah generator prosedural bawaan (bukan mesh
kustom pengguna seperti Blender custom shapes), lebar kawat tampilan
tidak dimodelkan (data display-only).
K-RIG21: pose library adalah snapshot channel lokal RigSkeleton (bukan
Action Blender di substrat RigGraph/Clip — jalur Clip lama tidak diubah);
sampling breakdown memakai blend linier antar pose bertanda waktu
terdekat.
K-RIG22: foot locking memakai FABRIK use_tail=false + align orientasi
lokal (bukan solver IK dua-tulang analitik Rigify); retarget penuh
memakai propagasi parent segar per-bone (lebih lambat dari snapshot lama
di `retarget_pose_from` yang dipertahankan untuk kompatibilitas).
K-RIG23: hanya kernel picking/seleksi headless (keputusan pemilik: UI
viewport saja — tidak ada editor viewport penuh di crate ini); picking
memakai jarak segmen-segmen (bukan BVH mesh) dengan radius toleransi
per panggilan.
K-RIG24: metadata VRM berupa extras preset-mapping (blok ekstensi VRM
penuh bukan bagian ekspor ini); bobot morph mesh-level memakai bank part
pertama yang memuat target (satu mesh glTF bersama untuk semua part);
op lang `generate` membuang metadata stack entries (spaces/influence
per-entry hanya bertahan di varian constraint-nya).
K-RIG4: konversi space disederhanakan pada level channel pose Aetheria
(World/Pose/LocalWithParent/Local/Custom sebagai matriks space sumber lalu
konversi parent biasa — bukan evaluasi matriks penuh Blender per-space);
Shrinkwrap memakai segmen tulang target (bukan permukaan mesh target penuh);
StretchTo tanpa smoothing bulge min/max (`USE_BULGE_MIN/MAX`); ChildOf di
stack memakai channel penuh (toggle per-sumbu belum ada di varian lama);
evaluator legacy bertahap dipertahankan untuk stack lama.
K-RIG5: stiffness/lock/IK-limit diterapkan sebagai follow-factor & clamp
komponen Euler-XYZ di writeback FABRIK (bukan weighting DOF di solver
Jacobian Blender); `ik_stiffness` diartikan follow-factor (1=penuh —
default mempertahankan perilaku lama); `rot_weight` diterapkan pasca-solve
sehingga posisi tail dapat bergeser (trade-off substrat FABRIK, bukan
solver gabungan posisi+orientasi); stretch writeback memakai faktor
relatif-parent agar pewarisan skala tidak compounding.
K-RIG6: mode Itasc mengabaikan pole target (tidak ada tugas pole di solver
twist skeleton-native; bidang tekuk ditentukan null-space WDLS + task
orientasi), dan solver SDLS berbasis RigGraph (hinge DOF) tetap terpisah —
`IkSolverKind::Sdls` tidak diekspos karena substrat DOF-nya tidak cocok
dengan kuaternion skeleton.
K-RIG7: path kurva adalah polyline armature-space (transform objek kurva
Blender adalah tanggung jawab pemanggil; `no_root` disimpan tetapi
netral secara matematis di substrat ini); sphere-intersection memakai
penyelesaian kuadratik per segmen (Blender memakai secant pada tabel
tessellasi); konversi posisi→channel mengasumsikan pewarisan skala Full
dari parent (mode inherit lain pada bone parent dapat menggeser hasil).
K-RIG8: heel pivot kaki (Rigify) tidak dihitung sebagai field terpisah —
setup snap mengembalikan stretch ratios per-bone; pole recovery memakai
jarak satu panjang tulang tengah (bukan konstanta arbitrary lama).
K-RIG9: DQS berskala memakai dekomposisi rigid+`S_blend` di sekitar pivot
berbobot (bukan pivot-dual-quaternion Blender — eksak untuk bone tunggal,
terdokumentasi di kode); envelope fallback memakai ambang total bobot VG
≤1e-4 (Blender memakai flag `deformed` per entri dvert); centers CoR stage
yang kosong (mesh tanpa tris) diganti posisi berjalan.
