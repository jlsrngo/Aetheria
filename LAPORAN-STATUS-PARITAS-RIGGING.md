# Laporan Status Paritas Blender — Rigging (Section 3)

Tanggal: 2026-12-11 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen induk: `DOKUMENTASI-RIGGING-SKINNING-SETARA-BLENDER.md` (kernel
K-RIG1–K-RIG24). Indeks semua domain: `LAPORAN-STATUS-PARITAS.md`.

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| II.2 / K-RIG1 subset + K-RIG6 subset | `vec_roll_to_mat3`/`mat3_to_vec_roll` rumus pin (round-trip teruji); field `roll/hinge/inherit_scale(6 mode)/scale/deform/connected` di `RigBone` (serde-default, JSON lama tetap terbaca); komposisi pose `evaluate_world_poses` menghormati hinge + 6 mode inherit-scale via polar dekomposisi linear-part parent (`skin_mat` kini memuat skala; default lama identik saat scale=1 & Full); `BoneCollection` + visibility/solo semantics di `RigSkeleton`; iTaSC-style directional joint-limit weighting di SDLS (`joint_limit_weight_margin`, default off = perilaku lama) | `e7d2537` |
| K-RIG1 lengkap | Sisa: typed per-bone custom props (Float/Int/Bool + min/max/soft/default), `RotationMode` (Quaternion/Euler(6 order)/AxisAngle) + channel sync dua arah, transform locks (loc/rot/scale axes + rot-W), `local_location` di komposisi, `relative_parenting` sebagai data edit-time, `BoneColor` custom (preset palette = data tema UI, tidak direproduksi), display attrs (`draw_type/use_in_front/envelope radii/custom_shape`), selection sets, `RigSkeleton.rest_position` (evaluasi channel rest), PARBONE: helper `parbone_world_transform` di rigging + `SceneEntity.parent_bone` + hook evaluasi scene-core (mesh follower kaku mengikuti delta skin bone) | `0417f72` |
| K-RIG2 Bendy Bones | `graph/bbone.rs`: segmen spline kubik-Bezier mengikuti `armature.cc` pin (`spline_params_get` handle Auto/Absolute/Relative/Tangent, `handles_compute` dengan `cubic_tangent_factor_circle_v3`, `equalize_cubic_bezier` 32 sampel + bobot skala log, `ease_handle_axis`, matriks segmen `vec_roll_to_mat3`+skala XZ); mode Straight mengabaikan handle; `deform_point_bbone` mem-blend deform matriks segmen berurutan (lerp/slerp — Blender memakai dual-quaternion, deviasi tercatat) | `f557a9e` |
| K-RIG3 naming/symmetry/rest ops | Port `BLI_string_flip_side_name` (suffix/prefix L/R + kata left/right + strip nomor), `side_of`, `auto_name_by_axis` (X .L/.R, Y .F/.B, Z .T/.B via midpoint, rename merambat ke parent/collections/selection/BBone refs), `symmetrize_skeleton` penuh (nama dua-tahap agar rantai parent benar, mirror head/tail/roll/limits/BBone curve offsets/custom props/collections), `recalculate_roll` (Tangent/Z/X/View/Cursor), `flip_quaternions`, `apply_pose_as_rest_pose` (selected/all), `subdivide_bone`/`extrude_bone`/`switch_direction` dasar | `c2b11e3` |
| K-RIG4 constraint stack | `drivers/constraints_stack.rs`: `RigConstraintEntry` (name/enabled/influence/owner+target `ConstraintSpace`/constinv) dievaluasi sekuensial per-entry (stack order, pose segar per entry); 18 varian baru di `RigConstraint`: CopyLocation (mask/invert/offset, space World vs channel), CopyScale (power/offset), CopyRotation (Replace/Add/Before/After), DampedTrack (shortest-arc `damptrack_do_transform`), LockedTrack (proyeksi bidang per `locktrack_evaluate`), TrackTo (port `vectomat` + up/target-Z-up), LimitScale, LimitDistance (Inside/Outside/OnSurface), Floor/MinMax (pos/neg + use_rotation), StretchTo (bulge pangkat + volume X/Z/XZ), MaintainVolume (Strict/Uniform/SingleAxis), FollowPath, ClampTo, Shrinkwrap (segmen tulang), Pivot (gate rot-axis + koreksi proyeksi), Action (channel values), Armature (blend berbobot + preserve volume); `compute_child_of_inverse` helper. Evaluator legacy bertahap tidak diubah | push ini |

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
(K-RIG1, K-RIG2, K-RIG3, K-RIG4 sudah lengkap di atas):

1. K-RIG5 standard IK pole target/stretch/stiffness + wiring ke `RigSystem`.
2. K-RIG6 wiring iTaSC/SDLS sebagai mode solver `RigConstraint` (kernel solver SDLS sudah ada).
3. K-RIG7 Spline IK.
4. K-RIG8 FK/IK snapping dengan pole recovery + SwitchParent/visual keying.
5. K-RIG9 deform mixer: Bone Envelopes, DQS scale/shear correction, multi-modifier blending.
6. K-RIG10 Bone Heat penuh (Laplacian (L−H)w=Hp + BVH ray visibility).
7. K-RIG11 BBW + Envelope Weighting.
8. K-RIG12 secondary deformers/dynamic weight/mask modifiers.
9. K-RIG13 weight paint brushes + selection masking + transfer weights.
10. K-RIG14 twist bone extraction di `RigSystem`/Rig-Pipe.
11. K-RIG15 shape keys penuh (relative chaining, vgroup mask, pin, folders, glTF targets).
12. K-RIG16 driver system (Distance/RotDiff/Prop, combination shapes, RBF/PSD).
13. K-RIG17 facial rig standar (ARKit 52 names lengkap + super_face).
14. K-RIG18 Rigify 3-tier generator engine — *generator minimal* per keputusan pemilik.
15. K-RIG19 katalog metarig/feature sets — *generator minimal* per keputusan pemilik.
16. K-RIG20 bone widgets (WGT-*) + warna koleksi.
17. K-RIG21 pose library & breakdown tools.
18. K-RIG22 retargeting proporsi + foot-locking + motion paths.
19. K-RIG23 interaksi pose viewport — UI hanya untuk viewport per keputusan pemilik (kernel picking/display math + permukaan viewport seperlunya).
20. K-RIG24 GBNF `rig_studio` ekspansi + serialisasi glTF/VRM lengkap (targets).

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
K-RIG4: konversi space disederhanakan pada level channel pose Aetheria
(World/Pose/LocalWithParent/Local/Custom sebagai matriks space sumber lalu
konversi parent biasa — bukan evaluasi matriks penuh Blender per-space);
Shrinkwrap memakai segmen tulang target (bukan permukaan mesh target penuh);
StretchTo tanpa smoothing bulge min/max (`USE_BULGE_MIN/MAX`); ChildOf di
stack memakai channel penuh (toggle per-sumbu belum ada di varian lama);
evaluator legacy bertahap dipertahankan untuk stack lama.
