# Fase 2 — Rigging, IK, Grounding, dan Body Mechanics

> **Dependensi:** Fase 0–1. Gunakan evaluator/hierarchy rig yang sudah ada; jangan menambah solver duplikat.

## Audit kemampuan solver dahulu

Periksa existing IK/FK, constraints, coordinate spaces, bone limits, retargeting, collision queries dan pose evaluation. Pilih solusi berdasar rig dan workload nyata. Dua-bone IK untuk limbs bila cukup; evaluasi FABRIK/CCD untuk chain; full-body IK hanya bila batas solver dan use case memerlukannya.

## Deformation dan skinning

Audit ini menemukan CPU glTF skinning/morph weights (`gltf_skinning.rs`), DQS auto-weight/general skinning (`auto_weight.rs`) dan DQS 2.5D (`skin25d.rs`). Kehadiran ini bukan bukti kualitas deformasi atau seluruh jalur renderer/editor. Reuse skinning stack yang ada; bandingkan Linear Blend Skinning (LBS) dan Dual Quaternion Skinning (DQS) per asset, jangan mengganti metode global tanpa hasil visual/perf dan compatibility review.

Roadmap: weight import/paint + normalization; rest/pivot/roll dan twist distribution; pose-space corrective shapes/blendshapes; shoulder/clavicle, elbow, wrist, hip, knee, ankle deformation; volume preservation dan bounded squash/stretch; facial morph integration jika asset/renderer mendukung. Muscle-inspired deformation hanya setelah fixture menunjukkan residual yang metode sederhana tak tangani. Correctives harus versioned, maskable, editable dan tidak membuat salinan skeleton/evaluator.

Acceptance: render controlled arm raise, deep elbow bend, squat, walk/hip rotation dengan representative rigs; inspect silhouette, volume, joint collapse, skin cracks, normal artifacts dan morph interactions. Record mesh/rig/render settings, image comparison, frame cost/memory; validasi weight sum/finite data dan corrective limits. Human review wajib untuk visual quality.

## Kapabilitas sasaran

- Two-bone/FABRIK/CCD dan full-body solver sesuai kebutuhan tervalidasi.
- Foot/hand/look-at/spine IK, joint limits, blend weights.
- Foot planting/locking, ground probe, slope adaptation, penetration correction, contact persistence.
- Hand-object reach/grasp/contact dengan posisi dan orientasi sasaran.
- Center of mass/support estimation, weight shift, lean, reach, push/pull/lift/carry, fall/recovery.

## Integrasi dan safety

Solver bekerja pada pose graph/rig evaluation yang sama. Tetapkan urutan animator → IK/contact → physics/secondary hanya setelah audit mengidentifikasi urutan runtime saat ini. Hindari transform yang dievaluasi dua kali. Definisikan fallback jika target hilang, chain invalid, atau raycast/collision tidak tersedia. Batas iterasi/tolerance mencegah biaya tak terbatas. Mode deterministic harus mengunci timestep dan urutan operasi.

## Acceptance

- [ ] Skinning/weight validation checks finite weights, normalization, bone references and bounded corrective inputs.
- [ ] Shoulder raise, elbow flexion, squat/knee bend, hip rotation and ankle/foot roll render on representative rigs; compare LBS/DQS only when both paths exist.
- [ ] Corrective/blendshape stack composes with skeletal pose without duplicate evaluation or breaking existing assets.
- [ ] Image evidence, visual reviewer, mesh/rig settings and frame cost recorded; successful compile alone is not deformation acceptance.

- [ ] Kaki tertanam/menapak pada ground fixture dan slope yang diuji; foot sliding diukur.
- [ ] Hand target memenuhi positional dan orientation tolerance; target unreachable ditangani eksplisit.
- [ ] Joint limits dan singularity/zero-length chain diuji.
- [ ] Contact tetap stabil selama planted interval; release saat transisi dengan benar.
- [ ] Body balance diperiksa pada reach/lift/push fixtures, bukan diklaim dari IK saja.
- [ ] Runtime cost/iteration count dicatat untuk beberapa rig.
- [ ] Existing rig/project tetap kompatibel.
