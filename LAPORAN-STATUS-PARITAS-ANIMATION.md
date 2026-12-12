# Laporan Status Paritas Blender — Animation & Motion (Section 4)

Tanggal mulai: 2026-12-12 · Pin Blender: `065ab41fcccc5451775000235a745af0d48f4cb2`
Dokumen spesifikasi: `DOKUMENTASI-ANIMATION-MOTION-SETARA-BLENDER.md` (Bagian II.3,
kernel K-MOT1–K-MOT14). Indeks domain + aturan kerja: `LAPORAN-STATUS-PARITAS.md`.

Owner utama: `core/motion` (`core/timeline/`, `core/ir/`). Fase eksekusi per §10 dokumen:
A (kabel `core/motion` ↔ `UnifiedScene`) → B (kernel F-Curve/NLA) → C (Action slots,
Dope ops, kamera/fisika, kontrak LLM) → D (UI Studio tipis).

## Sudah selesai (per kernel — satu commit terverifikasi per area)

| Kernel | Isi | Commit |
|---|---|---|
| K-MOT3 Graph Editor I (fondasi) | `ScalarKeyframe` diperluas: `handle_left/right` 2D `[f32;2]`, `HandleType` (Free/Aligned/Vector/Auto/AutoClamped), `InterpMode` (Constant/Linear/Bezier + 10 Penner incl. Expo baru), `EasingDir`, `back_overshoot`, `elastic_amplitude/period`, `KeyframeType`; `correct_bezpart` port formula Blender pin (anti-loop clamp); `eval_bezier_segment_2d` (scan+bisection root-finder setara `findzero` pada segmen monoton); `recompute_auto_handles` port 2D cabang F-Curve `calchandleNurb_intern` (tvec×2.5614, clamp 5×, AutoClamped extremum lock + violate-align, mode `CONT_ACCEL`); `eval_back_param`/`eval_elastic_param` formula `BLI_easing_*` berparameter; evaluasi segmen via `eval_segment_at` (mode eksplisit di keyframe pertama ala `prevbezt->ipo`, handle 2D → jalur Bezier, selain itu jalur legacy `ease`/`bezier` persisten persis) | push ini |

| K-MOT4 Graph Editor II (FModifier stack) | `FcurveModifierEntry` common props Blender (`enabled/influence/restrict_range sfra..efra/blend_in/blend_out`, serde-flatten — JSON lama tanpa field tetap terbaca enabled/influence 1); eksekusi persis `evaluate_fcurve_ex`: time-modifiers (Stepped/Cycles/Limits-time) reverse-order dengan influence-blend, base eval, value-modifiers forward-order dengan `eval_fmodifier_influence` (port `fmodifier.cc`); FnGenerator `additive`; Envelope Blender sejati (`midval/ref_min/ref_max/points_minmax`, legacy multiplier tetap); Noise `modification` Replace/Add/Subtract/Multiply + `roughness/lacunarity/offset`; Limits time clamp; Smooth Gaussian Blender (`sigma/filter_width`, sampling kurva tak-termomodifikasi) di samping legacy key-smoothing; `FcurveSpec.samples` FPoint dense sebagai base curve | push ini |
| K-MOT5 Graph Editor III (curve ops) | File baru `core/timeline/curve_ops.rs`: `euler_discontinuity_filter` (+report) per-axis unwrap `±period` (radian/derajat); `simplify_fcurve`/`samples_to_keys` RDP (300 sampel sine → ≤25 key, galat terukur di test); `clean_keyframes` buang key kolinear; `smooth_keys`; `equalize_handles` samakan panjang handle; `mirror_keys` waktu/nilai + swap handle; `bake_fcurve_to_samples`/`keys_to_samples` + `samples_to_fcurve_spec` (FPoint); `sound_to_fcurve` dari envelope RMS ter-simplify | push ini |

| K-MOT1 Action datablock | File baru `core/timeline/action.rs`: `ActionClip` (id/name/frame_range/fps/groups/slots/markers) + `ActionChannelBag` (channel target-path deterministik, bone-rot quat keys, root keys) + `ActionGroup`/`ActionMarker`; sampling slot → channels/`MotionLayer`; `validate()` `[CHECK]`; `ScalarKeyframe` kini `Serialize/Deserialize+PartialEq` (serde-default, compatible) agar datablock round-trip JSON; oracle 2-slot independen | push ini |

Verifikasi K-MOT3: `cargo test -p motion --lib` → 56 passed (3 oracle baru:
clamp `correct_bezpart`, midpoint Bezier 2D = 2.625 vs linear 1.5, AutoClamped
extremum horizontal; Back dip berubah oleh overshoot; Elastic berparameter ≠ preset).

Deviasi tercatat: root-finder waktu→nilai memakai scan 64 + bisection (Blender
memakai solver kubik Cardano `findzero`); hasil identik pada segmen monoton.
Handle `Aligned` per-keyframe penuh diselesaikan sebagian via pasangan segmen
(panjang dipertahankan, arah = chord) — lihat doc-comment di kode.

## Belum dikerjakan (antrean sesuai §10)

1. **Fase A — kabel putus (K-MOT2/K-MOT4/K-MOT9 sebagian):** `AnimData` per entitas di
   `UnifiedScene` (active action/slot + NLA tracks + drivers dievaluasi satu pintu di
   `evaluate_at`); `material_keyframes` sample lewat `FcurveSpec` (API lama tetap sugar);
   `DriverSpec` terhubung ke scene (shapekey/material/light/camera).
2. **Fase B sisa (K-MOT4/K-MOT5/K-MOT7/K-MOT8):** FModifier common props
   (`enabled/influence/sfra..efra/blend_in/out`) + eksekusi stack-order sejati,
   FnGenerator `additive`, Envelope Blender (`midval/min/max`), Noise blend modes,
   `FPoint` samples + bake; `curve_ops.rs` (Euler discontinuity filter, simplify/clean,
   sound-to-fcurve); NLA penuh (Track/Strip, 5 blend, 3 extend, repeat/scale/reverse,
   transitions, meta, animated strip time/influence, bake-down).
3. **Fase C (K-MOT1/K-MOT6/K-MOT10–K-MOT13):** `ActionClip`/`ActionSlot`/`ActionGroup`,
   Dope ops (`stagger_hierarchy`, retime/shift/snap, cycle-aware, KeyingSets, markers
   `.words.json`), kamera (FOV/DoF fcurve, CameraCut), `physics_kinematic_blend` +
   `bake_physics_to_action`, `UniversalMotionDoc` v2 fields + GBNF ops baru + telemetry tool.
4. **Fase D (K-MOT14):** hapus evaluator duplikat TS `motionCurveMath.ts`, hubungkan
   `MotionEditorSuite.tsx` ke `core/studio-host` → `UnifiedScene`.
5. **Gate akhir dokumen:** oracle numerik `cargo test -p motion` + integrasi
   `UnifiedScene` + `cargo check --workspace --tests`; `test:fast` 1× di akhir kampanye.
