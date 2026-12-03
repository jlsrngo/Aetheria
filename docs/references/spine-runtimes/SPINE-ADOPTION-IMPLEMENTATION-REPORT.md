# Laporan Implementasi Adopsi Konsep Spine Runtimes (Clean-Room P0–P2)

Dokumen ini mencatat implementasi clean-room di Aetheria berdasarkan [`SPINE-RUNTIMES-MOTION-ADOPTION.md`](SPINE-RUNTIMES-MOTION-ADOPTION.md). **Tidak ada kode, binary, ataupun dependensi dari Esoteric `spine-runtimes` yang di-vendor atau disalin**; seluruh fitur dibangun di atas `MotionClipDef`, `SkeletonPose`, `skin25d`, `cutout_rig`, dan `constraints` dengan lisensi `GPL-3.0-or-later`.

---

## Pemetaan Implementasi per Prioritas

| Prioritas | Komponen & Lokasi Kode | Kemampuan yang Terpasang |
| --- | --- | --- |
| **P0** | [`animation_state.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/animation_state.rs), [`skeleton.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/skeleton.rs), [`motion_clip_def.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/motion_clip_def.rs) | `AnimationState` multi-track (hingga 32 track), crossfade `mixDuration`, antrean `QueuedClip`, `hold_last`, layer aditif relatif terhadap setup pose (`SkeletonPose::add_additive_delta`), scrub deterministik tanpa double-fire, dan timeline `AnimationEventKey` dengan validasi `[PERIKSA]` |
| **P1a** | [`motion_clip_def.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/motion_clip_def.rs), [`animation_state.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/animation_state.rs), [`skin25d.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/skin25d.rs), [`cutout_rig.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/cutout_rig.rs) | `SlotAttachmentTimeline` (swap/sembunyikan slot saat playback tanpa rebuild skeleton), `DrawOrderKey` (`deltaZ` dinamis per slot), serta `DeformTimeline` per-vertex (mendukung offset penuh maupun cage 4-corner/grid `apply_2d_vertex_deform` pada mesh DQS dan kartu 2.5D) |
| **P1b** | [`skin25d.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/skin25d.rs), [`cutout_rig.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/cutout_rig.rs) | Geometric convex clipping (`CutoutClipPolygonSpec` + `clip_mesh_by_convex_polygon` Sutherland–Hodgman dalam ruang `"uv"` maupun `"world_xy"`) yang benar-benar memotong geometri segitiga, bukan hanya mengubah `z_order` |
| **P2** | [`constraints.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/constraints.rs), [`scene_physics.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/scene_physics.rs) | `RigConstraintKind::Transform` (mix rotasi, translasi, skala, dan shear XY berparameter penuh) dan `RigConstraintKind::Slider` (parameter ternormalisasi `0..1` atau dikemudikan sumbu bone sumber) + helper pose blend `evaluate_slider_pose_mix` |
| **Integrasi Scene** | [`schema.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/schema.rs), [`scene_assets.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/scene_assets.rs), [`scene.rs`](file:///e:/JS/ArunakiNexus/core/aetheria-rig/src/scene.rs) | `ActorSpec.animationTracks` (`AnimationTrackItemSpec`) memutar `MotionClipDef` (`embedded:joy_dance`, file `.motion.json`, atau `inlineClip`) tanpa menduplikasi format frame di `UniversalMotionDoc` |

## Batas yang Sengaja Dipertahankan
- **P3 (Importer Spine JSON/binary):** tidak disertakan karena berstatus opsional setelah review legal lisensi Esoteric (§9.4, §11.3).
- **IK, Physics, dan 360° Raster:** tetap ditangani oleh `skeleton.rs`, `bake.rs`/`spring.rs`/`cloth_sim.rs`, dan pipeline `turnaround_bake`/`visual_hull` tanpa duplikasi solver.
