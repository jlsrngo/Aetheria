# Audit & Adopsi Clean-Room: MaxLiu22/Motion2MixamoRig

Audit terhadap repositori [`MaxLiu22/Motion2MixamoRig`](https://github.com/MaxLiu22/Motion2MixamoRig) dan perbandingan dengan pipeline motion retargeting Aetheria.

## 1. Status Lisensi (Batas Hukum & Distribusi)

- **Kode pipeline `Motion2MixamoRig` sendiri (`motion2mixamorig/mixamo/*`, `stabilize_kp2d.py`):** dirilis di bawah **Apache-2.0**.
- **Komponen ekstraksi upstream (sesuai `NOTICE.md`):**
  - `GVHMR` — **Non-commercial research purposes only**.
  - `SMPL-X` body model (`SMPLX_NEUTRAL.npz`) — **Non-commercial scientific research / registration-gated**.
  - `YOLOv8` person detector — **AGPL-3.0**.
  - Adobe Mixamo characters — tunduk pada Adobe Terms of Use (aset tidak disertakan).
- **Keputusan Aetheria:** **DILARANG** membundel `GVHMR`, `SMPL-X`, `YOLOv8`, atau checkpoint inference-nya ke dalam repo/build. Jalur ekstraksi video Aetheria tetap menggunakan [`core/ref_extractor/marker_tracker.py`](../../../core/ref_extractor/marker_tracker.py) + [`core/aetheria-rig/src/marker_solver.rs`](../../../core/aetheria-rig/src/marker_solver.rs) yang bebas dependensi non-komersial/AGPL, sementara teknik matematika retargeting pure-algorithmic diadopsi secara **clean-room**.

## 2. Perbandingan Kemampuan Sebelum Adopsi

| Area | `Motion2MixamoRig` | Aetheria Sebelumnya | Gap Nyata & Keputusan |
|---|---|---|---|
| Video/Foto -> Pose | `GVHMR` + `HaMeR` (`SMPL-X` / `MANO`) | [`marker_tracker.py`](../../../core/ref_extractor/marker_tracker.py) (LK optical flow + anchor vision) + [`marker_solver.rs`](../../../core/aetheria-rig/src/marker_solver.rs) | Tidak perlu mengganti tracker; namun rawan **L/R swap** saat berputar menyamping (`stabilize_kp2d`). **Diadopsi clean-room (`stabilize_lr_swaps`)**. |
| Kalibrasi T-Pose & Kiralitas | `anatomical_axes` (`Right/Up/Forward`), `det < 0` reflection flag (tanpa polar/SVD flip diam-diam) | `retarget_gltf_clip_to_target` di [`gltf_clip_retarget.rs`](../../../core/aetheria-rig/src/gltf_clip_retarget.rs) memakai konjugasi rest parent langsung | Belum ada inspeksi `det(basis)` / reflection check antar-rig sumber vs target. **Diadopsi clean-room (`measure_model_anatomical_axes`, `measure_retarget_alignment`)**. |
| Foot-Lock & Jangkauan Pinggul | Hysteresis kontak 4 kanal (tumit & bola kaki terpisah) + `hip_reach_delta` Dykstra 2-bola 3D | [`bvh_retarget.rs`](../../../core/aetheria-rig/src/bvh_retarget.rs) hanya mengunci pergelangan kaki (`Foot`) dan menarik `hips.y` vertikal saja | Saat jinjit/pivot di bola kaki atau langkah lebar horizontal, tumit terkunci kaku atau pinggul tidak bergeser 3D. **Diadopsi clean-room (`hysteresis_stance_mask`, dual heel+ball tracking saat `ToeL`/`ToeR` ada, `hip_reach_delta_two_balls`)**. |
| Kontinuitas Quaternion & Jari Mixamo | Hemisfer quaternion (`dot < 0 -> -q`) + basis transfer jari `D_b^T * C * R * C^T * D_b` | `gltf_clip_retarget.rs` sebelumnya hanya memetakan 22 tulang badan utama | Klip Mixamo (`mixamorig:LeftHandIndex1..`) belum dipetakan ke tulang jari VRM (`leftIndexProximal..`) dan rotasi antar-keyframe belum dijamin satu hemisfer. **Diadopsi clean-room (`canonical_finger_key` + double-cover check)**. |

## 3. Perubahan Clean-Room yang Diterapkan

1. [`core/aetheria-rig/src/bvh_retarget.rs`](../../../core/aetheria-rig/src/bvh_retarget.rs):
   - Menambahkan `hysteresis_stance_mask`, pembersihan kedipan `< min_run` sebelum gap-filling di `clean_stance_mask`, dan tracking **tumit + bola kaki (`ToeL`/`ToeR`)** dengan bobot transisi C2 (`contact_blend_weights`) agar pivot jinjit alami tanpa menjepit tumit ke lantai.
   - Menambahkan proyeksi Dykstra 2-bola 3D `hip_reach_delta_two_balls` untuk pergeseran pinggul minimal menjaga kedua kaki tertanam tetap dalam jangkauan.
   - Menjamin kontinuitas tanda quaternion (`dot < 0 => -q`) di seluruh frame `rots_per_frame`.
2. [`core/aetheria-rig/src/gltf_clip_retarget.rs`](../../../core/aetheria-rig/src/gltf_clip_retarget.rs):
   - Menambahkan `measure_model_anatomical_axes` (`AnatomicalAxesReport`) dan `measure_retarget_alignment` (`RetargetAlignmentReport`) untuk mendeteksi basis tangan-kiri / refleksi (`det < 0`) dan selisih sudut hadap (`facingYawDeltaDeg`).
   - Menambahkan pemetaan alias jari standar Mixamo ↔ VRM/Blender (`canonical_finger_key`) dan penjagaan hemisfer quaternion per channel rotasi (`retarget_gltf_clip_to_target`).
3. [`core/ref_extractor/marker_tracker.py`](../../../core/ref_extractor/marker_tracker.py):
   - Menambahkan `stabilize_lr_swaps` sebelum `enforce_bone_length_consistency` untuk menstabilkan pertukaran kiri/kanan bahu, siku, tangan, lutut, dan kaki saat profil sempit/berbalik arah.
