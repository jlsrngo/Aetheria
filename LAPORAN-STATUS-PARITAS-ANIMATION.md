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

| K-MOT7 NLA engine | `overlay.rs`: `NlaTrack/NlaStrip/NlaStack`, 5 blend mode (Replace/Add/Subtract/Multiply/Combine — combine: loc additive, rot quat-multiply, scale multiplikatif), 3 extend mode, trim/repeat/scale/reverse, channel/bone masks, solo/muted; hold-before-start hanya clip pertama per track (agar transisi sekuensial tidak tertimpa) | push ini |
| K-MOT8 NLA II | Transition strips (blend pose ujung→awal antar clip, slerp bone) + `auto_blend_transitions`; Meta strips rekursif; `animated_influence` & `animated_strip_time` (strip FModifiers menempel ke kurva animasi strip, ala Blender); `bake_nla_to_action` (bake-down, reproduksi live <1e-4 di grid sampel) | push ini |
| K-MOT6 Dope Sheet | File baru `dope_ops.rs`: `retime_range_keys/shift_keys/snap_keys_to_frame/stagger_channels` (delay per level rantai tulang), `cycle_aware_lock`, `KeyingSet` 6 preset Blender, `TimelineMarker` + `markers_from_words_json` (format `.words.json` core/audio) + `active_camera_at` (jalur K-MOT10) | push ini |
| K-MOT9 Drivers terpadu | `driver_eval.rs`: `SceneDriverSpec/DriverVarBinding/DriverVarSource` (Property/BoneChannel/EntityChannel/RotationalDifference/Distance/Time) + `SceneEvalContext` + `evaluate_all_drivers` (target map, duplikat `[CHECK]`) | push ini |
| K-MOT2 AnimData (sisi motion) | File baru `anim_data.rs`: `AnimData` per entitas (active slotted action + NLA + tweak additive bone-only + overrides + drivers) & `evaluate_anim_data` satu pintu (driver membaca channel pose hasil animasi); wiring `UnifiedScene` menyusul di bawah | `28e1b05` |
| K-MOT2/K-MOT11 wiring scene + K-MOT10 kamera + K-MOT12 fisika | `UnifiedScene`: `action_registry/anim_data/material_fcurves/camera_fcurves/timeline_markers`; `evaluate_at` menjalankan AnimData (bone offsets), driver `mat:`/`shapekey:` menulis material+shapekey, `sample_material_param` kini FcurveSpec-first (legacy tetap sugar), kamera `sample_camera_param` + cut markers; `physics_kinematic_blend` slerp pose kinematik↔ragdoll Jolt; `bake_physics_to_action` (motion, greedy tolerance) | push ini |
| K-MOT13 kontrak LLM v2 | `UniversalMotionDoc`: `actions/nlaTracks/fcurveChannels/drivers/markers` (serde-default, v1 utuh) + `UniversalKeyframe` handle/interp fields + kamera `focusDistance/fStop`; validasi penuh `[CHECK]` (action unik, strip→action dikenal, marker cameraCut sah); `MotionIrProgram` membawa actions/anim_data/fcurves/drivers/markers; GBNF +11 op komposisional; telemetry `animation` di tool `universal_motion` (validate/apply) + apply mendaftarkan actions/AnimData/markers ke scene; oracle: round-trip JSON v2 + IR + e2e scene `motion_anim_parity.rs` | push ini |

Verifikasi K-MOT3: `cargo test -p motion --lib` → 56 passed (3 oracle baru:
clamp `correct_bezpart`, midpoint Bezier 2D = 2.625 vs linear 1.5, AutoClamped
extremum horizontal; Back dip berubah oleh overshoot; Elastic berparameter ≠ preset).

Deviasi tercatat: root-finder waktu→nilai memakai scan 64 + bisection (Blender
memakai solver kubik Cardano `findzero`); hasil identik pada segmen monoton.
Handle `Aligned` per-keyframe penuh diselesaikan sebagian via pasangan segmen
(panjang dipertahankan, arah = chord) — lihat doc-comment di kode.

| K-MOT14 UI Studio tipis | Endpoint `POST /api/studio/motion/sample` (studio-host, sampling Rust murni: channels/FcurveChannels series+values, drivers, AnimData pose+drivers utk doc v2) + route; TS: evaluator lokal **dihapus** dari `motionCurveMath.ts` (sisa: tipe, `recomputeKeyframeHandles` drag-helper, default builder), klien tipis baru `motionSampleClient.ts` (konversi frame→detik + driver→ekspresi scripted), `MotionEditorSuite` & preview offsetY `Timeline.tsx` kini membaca sampel Rust (fallback macet-ke-titik-keyframe bila engine tak terjangkau); `DriverKind::Scripted` kini struct-variant JSON `{"kind":"scripted","expression":...}` agar driver dari JSON LLM/UI bekerja; oracle: Rust test endpoint + vitest konversi/helper (4 test) + tsc bersih di file tersentuh | push ini |

## Belum dikerjakan (antrean sesuai §10)

1. **Penutupan sisa Fase A/C (`b5b6527b`, `dc3ff858`):**
   - `modifier_fcurves` + `effective_poly_part_at` (`UnifiedScene`) menganimasikan parameter numerik `ModifierStack` per-frame via `FcurveSpec`.
   - `gp_parameter_overrides` terhubung ke `fx:<db>/<idx>/<field>` baik di evaluasi CPU stroke maupun image-space GPU FX (`gp_shader_fx_to_gpu`).
   - `compile_action_sequence_to_action_and_nla` menjembatani `CharacterActionSequence` langsung ke `ActionClip` + `NlaTrack` tanpa mengubah JSON `aetheria.universal-motion/v1`.
   - `MOT-01` (`HoldForward` pada strip ke-2+), `MOT-02` (penyeragaman `world.soft_bodies` vs `cloth_bindings`), dan `MOT-03` (propagasi delta animasi via `evaluate_at`) telah mendarat (`c225e8ef`/`569578d6`).
2. **Sisa non-blokir / UI:** Playwright browser E2E K-MOT14 berada di luar scope headless engine Rust.
3. **Gate akhir dokumen (LULUS):** `cargo check --workspace --tests` exit 0; `cargo test -p motion --lib` **112 passed, 0 failed**; `cargo test -p scene-core --lib` **220 passed, 0 failed**.
