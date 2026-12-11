# Laporan Status Paritas Blender — Rigging (Section 3)

Tanggal: 2026-12-11 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen induk: `DOKUMENTASI-RIGGING-SKINNING-SETARA-BLENDER.md` (kernel
K-RIG1–K-RIG24). Indeks semua domain: `LAPORAN-STATUS-PARITAS.md`.

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| II.2 / K-RIG1 subset + K-RIG6 subset | `vec_roll_to_mat3`/`mat3_to_vec_roll` rumus pin (round-trip teruji); field `roll/hinge/inherit_scale(6 mode)/scale/deform/connected` di `RigBone` (serde-default, JSON lama tetap terbaca); komposisi pose `evaluate_world_poses` menghormati hinge + 6 mode inherit-scale via polar dekomposisi linear-part parent (`skin_mat` kini memuat skala; default lama identik saat scale=1 & Full); `BoneCollection` + visibility/solo semantics di `RigSkeleton`; iTaSC-style directional joint-limit weighting di SDLS (`joint_limit_weight_margin`, default off = perilaku lama) | `e7d2537` |

## Belum dikerjakan (antrean domain rigging)

Mengikuti tabel kernel di dokumen induk, terverifikasi satu per satu
(K-RIG1 sudah lengkap di atas):

1. K-RIG3 naming conventions, symmetrize penuh, apply-pose-as-rest.
2. K-RIG4 constraint stack lengkap (30 tipe) + konversi 5 space.
3. K-RIG5 standard IK pole target/stretch/stiffness + wiring ke `RigSystem`.
4. K-RIG6 wiring iTaSC/SDLS sebagai mode solver `RigConstraint` (kernel solver SDLS sudah ada).
5. K-RIG7 Spline IK.
6. K-RIG8 FK/IK snapping dengan pole recovery + SwitchParent/visual keying.
7. K-RIG9 deform mixer: Bone Envelopes, DQS scale/shear correction, multi-modifier blending.
8. K-RIG10 Bone Heat penuh (Laplacian (L−H)w=Hp + BVH ray visibility).
9. K-RIG11 BBW + Envelope Weighting.
10. K-RIG12 secondary deformers/dynamic weight/mask modifiers.
11. K-RIG13 weight paint brushes + selection masking + transfer weights.
12. K-RIG14 twist bone extraction di `RigSystem`/Rig-Pipe.
13. K-RIG15 shape keys penuh (relative chaining, vgroup mask, pin, folders, glTF targets).
14. K-RIG16 driver system (Distance/RotDiff/Prop, combination shapes, RBF/PSD).
15. K-RIG17 facial rig standar (ARKit 52 names lengkap + super_face).
16. K-RIG18 Rigify 3-tier generator engine — *generator minimal* per keputusan pemilik.
17. K-RIG19 katalog metarig/feature sets — *generator minimal* per keputusan pemilik.
18. K-RIG20 bone widgets (WGT-*) + warna koleksi.
19. K-RIG21 pose library & breakdown tools.
20. K-RIG22 retargeting proporsi + foot-locking + motion paths.
21. K-RIG23 interaksi pose viewport — UI hanya untuk viewport per keputusan pemilik (kernel picking/display math + permukaan viewport seperlunya).
22. K-RIG24 GBNF `rig_studio` ekspansi + serialisasi glTF/VRM lengkap (targets).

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
