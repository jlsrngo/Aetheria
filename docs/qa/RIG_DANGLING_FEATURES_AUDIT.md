# Audit Fitur Gantung & Belum Maksimal (`aetheria-rig` & `rig_studio`)

**Tanggal:** 2026-11-30  
**Scope:** `core/aetheria-rig/src/` & integrasi runtime di `core/aetheria-engine/src/`  
**Tujuan:** Menginventarisasi fitur rigging, animasi, fisika, dan rendering yang sudah dibangun di library atau example, tetapi masih setengah tersambung (*dangling*) atau belum dipakai di jalur produksi.

---

## Ringkasan Eksekutif

Mesin `aetheria-rig` sudah memiliki banyak modul tingkat studio (shader `NprV2` dengan shadow map 2048×2048, kurva F-Curve anime, `HandPose`, `ControlRigKeyframe`, `PartSetSpec`, `solve_ccd_ik_chain`), namun **jalur produksi (`rig_bridge` / `rig_studio`) dan pipeline `.vrm`/`.glb` baru menyalakan sebagian kecilnya**. Akibatnya, kualitas visual dan gerak di aplikasi masih tertinggal dari kapasitas engine yang sebenarnya sudah ada di repo.

---

## 1. Rendering & Shading

### 1.1 `RenderProfile::NprV2` & `painterly_strength` mati di jalur produksi
- **Kondisi kode:**
  - `RigRenderer::new()` (`core/aetheria-rig/src/renderer.rs:654-655`) memakai default `render_profile: RenderProfile::Legacy` dan `painterly_strength: 0.0`.
  - Pemanggil produksi (`render_rig_preview_png_sync`, `render_rig_film_mp4_sync` di `core/aetheria-engine/src/studio/rig_bridge/mod.rs:167,195` dan `execute_rig_studio` di `core/aetheria-engine/src/tool/rig_studio.rs:257`) tidak pernah memanggil `renderer.set_render_profile(RenderProfile::NprV2)`.
  - Saat ini `RenderProfile::NprV2` hanya diaktifkan di `core/aetheria-rig/examples/vrm_360_turnaround.rs:544,704`.
- **Dampak:** Di UI/`rig_studio`, fitur `NprV2` (directional shadow map 2048×2048 3×3 PCF di `shaders/shadow_depth.wgsl`, shading sRGB linear, Filmic tonemapping, mipmap + anisotropy 8×) tidak aktif sama sekali.

### 1.2 Properti MToon VRM dibuang saat loading
- **Kondisi kode:**
  - `parse_mtoon_outline_width()` (`core/aetheria-rig/src/gltf_model.rs:521-556`) hanya mem-parse `outlineWidthMode` / `outlineWidthFactor` (VRM 1.0) dan `_OutlineWidthMode` / `_OutlineWidth` (VRM 0.0).
  - Field material MToon lain (`shadeColorFactor`, `rimColorFactor`, `parametricRimLiftFactor`, `shadingShiftFactor`, matcap) tidak disimpan di `GltfPrimitive` (`core/aetheria-rig/src/gltf_model.rs:25-42`).
  - `emit_gltf_actor_smooth()` (`core/aetheria-rig/src/gltf_actor.rs:1313-1333`) menggantinya dengan multiplier warna dan `rim_strength` statis (`0.35` untuk face/skin, `0.65` untuk lainnya).
- **Dampak:** Warna bayangan cel, rim light, dan karakter shading asli dari pembuat model `.vrm` tidak terbawa ke hasil render.

---

## 2. Pipeline `.vrm` / `.glb` (Tertinggal dari Jalur Mannequin)

### 2.1 `hand_pose`, `hand_l_pose`, `hand_r_pose` tidak tembus ke VRM
- **Kondisi kode:**
  - `TimelineBeat` (`core/aetheria-rig/src/schema.rs:384-389`) dan `ActorTimelineState` (`core/aetheria-rig/src/motion.rs:37-39,172-174`) sudah membawa `hand_pose`, `hand_l_pose`, `hand_r_pose`.
  - `RigScene` hanya memanggil `resolve_hand_poses()` pada cabang mannequin 3D (`core/aetheria-rig/src/scene.rs:508-515`).
  - Cabang VRM (`apply_world_skeleton_retarget()` di `core/aetheria-rig/src/gltf_actor.rs:374-460`) masih menentukan pose jari secara hardcode dari `action_name` (`joy_dance`, `walk`, `talk_gesture`) dan ketinggian tangan.
- **Dampak:** Arahkan pose jari deklaratif (`fist`, `point`, `peace`, `open`, `grip`, `clasp`) di JSON tidak berpengaruh pada karakter `.vrm`/`.glb`.

### 2.2 `look_at` hanya masuk ke `FaceState.look` dan tidak menggerakkan mata/kepala VRM
- **Kondisi kode:**
  - `TimelineBeat.look_at` diteruskan ke `FaceState.look` (`core/aetheria-rig/src/scene.rs:363`).
  - `morph_weight_for_target()` (`core/aetheria-rig/src/gltf_actor.rs:547-552,559-594`) hanya mengisi morph `look_left`/`look_right` dengan gelombang sinus di cabang `is_joy`, dan mengabaikan `face.look` pada seluruh aksi lain.
  - `map_vrm_bone_name()` (`core/aetheria-rig/src/gltf_model.rs:417-440`) belum memetakan `leftEye` / `rightEye`.
- **Dampak:** Arah lirikan mata (`look_at`) tidak bekerja pada karakter VRM.

### 2.3 `VRMC_vrm.expressions` (`textureTransformBinds` & `materialColorBinds`) belum diparse
- **Kondisi kode:** `gltf_model.rs` belum mem-parse tabel ekspresi VRM 1.0 (`extensions.VRMC_vrm.expressions`), terutama `textureTransformBinds` dan `materialColorBinds`.
- **Dampak:** Ekspresi yang bergantung pada offset UV/material (mis. ekspresi layar `robo_face` pada model seperti `Seed-san.vrm`) tidak berubah meski morph blendshape kepala berjalan.

### 2.4 `squash_stretch` tidak diterapkan ke VRM
- **Kondisi kode:**
  - `WorldSkeleton.squash_stretch` (`core/aetheria-rig/src/skeleton.rs:406,489`) dipakai oleh mannequin (`character_head.rs:27`, `character_limbs.rs:56`).
  - `emit_gltf_actor_smooth()` (`core/aetheria-rig/src/gltf_actor.rs:1194-1221`) memakai `Vec3::splat(norm_s)` yang seragam dan mengabaikan `skel.squash_stretch`.
  - Di `procedural.rs:277`, `joy_dance` bahkan memaksa `pose.squash_stretch = Vec3::ONE`.
- **Dampak:** Aksentuasi squash-and-stretch anime saat mendarat, melompat, atau *impact beat* hilang pada model VRM.

### 2.5 `VRMC_springBone` tanpa `colliderGroups` & ketidaksamaan mode stateful/stateless
- **Kondisi kode:**
  - `parse_vrm_spring_chains()` (`core/aetheria-rig/src/vrm_spring.rs:103-187`) belum mem-parse `colliders` / `colliderGroups`.
  - `apply_vrm_spring_bones_stateful()` (`core/aetheria-rig/src/vrm_spring.rs:310,341`) memakai batas clamp `drag` berbeda antara mode stateful (`[0.08, 0.24]`) dan stateless (`[0.42, 0.78]`), serta preview frame tunggal (`dt > 0.25`) otomatis jatuh ke jalur stateless.
- **Dampak:** Rambut/pita/kabel masih bisa menembus bahu atau kepala saat putaran cepat, dan perilaku fisika preview frame tunggal bisa berbeda dari render video berurutan.

---

## 3. Motion, Timing & IK

### 3.1 Preset `fcurve.rs` belum dipakai di `procedural.rs`
- **Kondisi kode:**
  - `fcurve.rs` sudah menyediakan `anime_snap`, `anime_anticipation`, `anime_overshoot`, `anime_hold`, dan `snappy_in_out` (`core/aetheria-rig/src/fcurve.rs:64-88`).
  - Saat ini `eval_fcurve_ease` hanya dipakai di `mannequin.rs:55` dan `control_rig.rs:263`.
  - `joy_dance` (`core/aetheria-rig/src/procedural.rs:91-305`) masih menggunakan kurva `sin()` dan `in_out_cubic` / `out_back`.
- **Dampak:** Transisi antar-beat terasa merata seperti sinusoid, belum punya aksen *hold → snap → overshoot* khas animasi anime/Pixar.

### 3.2 `ControlRigKeyframe` memotong overlay `TimelineBeat`
- **Kondisi kode:**
  - Ketika `actor.control_rig_keys` tidak kosong, `eval_actor_pose_at()` (`core/aetheria-rig/src/scene.rs:139-152`) langsung `return` sebelum tahap crossfade beat maupun overlay `talk_gesture`.
  - `ControlRigKeyframe` (`core/aetheria-rig/src/control_rig.rs:195-201`) juga belum memiliki field `hand_l_pose`, `hand_r_pose`, atau `squash_stretch`.
- **Dampak:** Aktor yang digerakkan `controlRigKeys` kehilangan layer bicara otomatis dan kontrol jari deklaratif per-keyframe.

### 3.3 Grounding VRM belum memakai pass IK pasca-smoothing
- **Kondisi kode:**
  - `GltfPoseSmoother::filter()` berjalan sesudah `apply_world_skeleton_retarget()` (`core/aetheria-rig/src/gltf_actor.rs:1064-1069`).
  - `solve_stance_xz_pin()` (`core/aetheria-rig/src/gltf_actor.rs:848-888,1202-1221`) menggeser `root_model` secara global berdasarkan vertex kaki terendah + anchor XZ, tanpa solve ulang 2-bone leg IK setelah smoothing.
- **Dampak:** Saat transisi gerak cepat, filter temporal meredam target IK kaki dan hanya bisa dikompensasi oleh geseran root global, bukan mengunci engkel kaki secara lokal.

---

## 4. Modul "Blender-Lite" yang Masih Tersangkut di Library / Example

### 4.1 `PartSetSpec` (`part_spec.rs` / `part_attach.rs`), `anime_base.rs`, `silhouette_guide.rs`
- **Kondisi kode:**
  - Sudah diekspor di `core/aetheria-rig/src/lib.rs`, namun `prepare_part_set()` hanya dipanggil di `core/aetheria-rig/examples/part_spike.rs:1164,1256` dan unit test.
  - `ActorSpec` (`core/aetheria-rig/src/schema.rs:174-225`) dan `rig_studio.rs` belum punya field/handler untuk memuat `part_set`.
- **Dampak:** Pipeline aksesori/properti relasional 3D belum bisa dipakai dari `rig-film.json` di aplikasi utama.

### 4.2 `solve_ccd_ik_chain` (`ik.rs:130`)
- **Kondisi kode:** Solver multi-bone CCD dengan `JointLimits` hanya dipakai oleh unit test (`core/aetheria-rig/src/ik.rs:236`).
- **Dampak:** Rantai artikulasi non-humanoid seperti lengan mekanik `robo_*` masih digerakkan pure FK gelombang sinus (`core/aetheria-rig/src/gltf_actor.rs:315-356`), belum bisa diarahkan ke target atau pose terbatasi sendi secara akurat.

---

## Prioritas Eksekusi yang Disarankan

1. **Quick win visual (effort kecil, dampak langsung):** Aktifkan `RenderProfile::NprV2` di `rig_bridge/mod.rs` dan `rig_studio.rs` (verifikasi hasil render UI terlebih dahulu).
2. **Paritas kontrak VRM:** Teruskan `hand_pose`/`hand_l_pose`/`hand_r_pose`, `face.look`, dan `squash_stretch` dari `TimelineBeat`/`WorldSkeleton` ke `gltf_actor.rs`.
3. **Kualitas gerak & fisika:** Terapkan preset `fcurve.rs` (`anime_anticipation`, `anime_snap`, `anime_overshoot`) pada transisi `joy_dance`, tambahkan parser `colliderGroups` di `vrm_spring.rs`, dan sambungkan `textureTransformBinds` VRM 1.0.
4. **Ekspansi rig modular:** Hubungkan `PartSetSpec` ke `ActorSpec` / `RigScene` dan manfaatkan `solve_ccd_ik_chain` untuk rantai `robo_*` bila diperlukan target-reaching.
