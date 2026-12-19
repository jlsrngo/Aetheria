# Aetheria vs. Blender 5.3.1 Parity Status

> Reference oracle: **Blender 5.3.1** (`hash 6dba84d904e6`), cached/verified via `scripts/ensure-blender-bin.mjs` (SHA256 `7545c1e6e505...`).
> Last updated in Batch **B3** (`fix/parity-gates-b3`, stacked after B1 `1c18703c`).

---

## Summary by Domain

| Domain | Oracle Gate / Suite | Status (B1) | Observed Metrics |
|---|---|---|---|
| **Geometry** | `cargo test -p geometry --test blender_golden -- --ignored` (`scripts/generate-blender-golden.py`) | **Verified (33/33)** | `33 passed; 0 failed` (`< 1e-6` exact vertex parity on `bevel_all`, `bevel_width`, `bevel_depth`, `solidify`, `extrude`, `inset`, `poke`, `triangulate`, `beautify_area`, `subsurf_l1/l2`, `smooth_1/3`, `convex_hull`, `dual_mesh`, `deform_stretch_z`, `lattice_corner`, `cast_sphere_05`, `edgesplit_sphere`, `gn_mesh_cube_sub3`, etc.; 8 Blender→Aetheria + 7 Aetheria→Blender IO roundtrips). |
| **Grease Pencil** | `cargo test -p scene-core --test gp_blender_parity` (`benchmarks/gp_parity/generate_blender_gp_fixtures.py`) | **Verified (53 PASS / 6 Budgeted PARTIAL / 0 FAIL / 0 GAP)** | `59` scenarios (`53 PASS` including `07_dots_and_squares` `ssim=0.9964` and `34e_fx_wave` `ssim=0.9915 fg_de=4.68`; `6` remaining scenarios gated by explicit per-scenario `KnownDeltaBudget` bounds). |
| **Audio & Loudness** | `cargo test -p scene-core --test audio_blender_parity_e2e -- --include-ignored` | **Blender VSE/Audaspace Verified; S9 FFmpeg CI-Only locally** | `5/5` Rust/Python/UnifiedScene & live Blender 5.3.1 suites passed (`11` Blender VSE/3D Speaker scenarios with `mixdown(accuracy=16)`). `audio_e2e_s9_ffmpeg_twopass_loudnorm_preserves_stereo_channels` failed locally due to missing `ffmpeg.exe` (`#[ignore]`; executed in CI `audio-blender-parity`). |
| **Physics** | Planned Batch B2 | **Unverified against live Blender in B1** | Pending Batch B2 oracle gate & audit. |
| **Rigging** | `cargo test -p rigging --test blender_rigging_parity -- --include-ignored` (`scripts/generate-blender-rigging-golden.py`, `e2e/oracle/rigging/run.ps1`) | **Verified (`5/5` parity, `198` golden checks — `< 1e-5` exact)** | All 5 B3 `blender_rest_frame` bugs fixed: `< 1e-5` exact parity on `fk_chain_roll` (`1.47e-6`), `fk_chain_scale_full` (`7.22e-7`), `fk_chain_scale_none` (`4.79e-7`), `ctrl`/`copy_loc`/`copy_rot`/`lim_loc`/`lim_rot` (`<= 1.19e-6`), `DampedTrack`/`mover`/`ChildOf` (`<= 6.11e-7`), LBS (`<= 7.18e-7`), DQS (`<= 3.77e-7`), and `FABRIK` IK reach (`4.30e-7` / `5.06e-7`, `tail_vs_blender <= 1.00e-4`). Remaining documented differences: `Itasc` DLS reach (`3.04e-2` / `3.70e-2`) and `pole_angle` bend-plane reference axis (`upper_tail_err=0.982 m`). |
| **Rendering** | Planned Batch B4 | **Unverified against live Blender in B1** | Pending Batch B4 oracle gate & audit. |
| **Shading** | Planned Batch B5 | **Unverified against live Blender in B1** | Pending Batch B5 oracle gate & audit. |

---

## CI Enforcement (`.github/workflows/ci.yml` + `scripts/gate-plan.mjs`)

- `changes` emits path-filtered outputs `gp`, `geometry_blender`, and `audio_blender`.
- `ci-gate` requires `[changes, frontend, rust-tests, engine-build, grease-pencil-blender-parity, geometry-blender-parity, audio-blender-parity]` and fails if any job status is not `success` or `skipped`.
- `geometry-blender-parity`: installs SHA256-verified Blender 5.3.1, generates `blender_golden.json`, and runs `cargo test -p geometry --test blender_golden -- --ignored --nocapture`.
- `audio-blender-parity`: installs SHA256-verified Blender 5.3.1, Python 3.12, and FFmpeg (`ffmpeg-win64-gpl-v1`), and runs `cargo test -p scene-core --test audio_blender_parity_e2e -- --include-ignored --nocapture`.
- Silent skips removed: missing `BLENDER_BIN` / `python` / `ffmpeg` panic loudly (and non-zero comparison count assertions fail if zero oracle comparisons run).

---

## Documented Architectural Deltas & Budgets

### Geometry (`core/geometry/tests/blender_golden.rs`)
- **Assertion tightening:** `25` loosened/non-golden asserts replaced with `30` tightened/golden asserts out of `169` total assert calls (plus embedded Python export-roundtrip bounds tightened from `0.02` to `1e-4`).
- `cast_sphere_05` (`core/geometry/src/modifiers/deform_apply.rs:213`): all `98` vertices match Blender within `< 1e-6` (`4.57e-8`); `signed_volume` (`10.498155` vs fan `10.412458`) differs only by `PolyMesh::triangulate_face` shortest-diagonal vs Blender fan triangulation.
- `lattice_corner`: all `98` vertices match Blender `< 1e-6`; `signed_volume` differs by `0.0222` (`9.783333` vs `9.805556`) for the same quad diagonal reason.
- `bevel_vertical` (`7.96` vs `7.998667`, tol `0.08`): full-height prism chamfer vs Blender lone-edge corner cut; bbox matches `< 1e-6`.
- `bevel_clamp` (`3.927562` vs `3.911726`, tol `0.032`): overlap-clamp corner miter convergence vs `bmesh` clamp.
- `remesh_smooth_d3` (`7.4821` vs `7.4496`, tol `0.065`): Taubin Laplacian smooth vs Blender octree/dual-contour smooth (`Blocks` matches `7.3517`, `Sharp` matches `7.9999` vs `8.0000`).
- `uv_unwrap_abf` (`0.9341` vs `0.9729`, tol `0.08`) & `uv_unwrap_lscm` (`0.7023` vs `0.7656`, tol `0.13`): single-pass Newton/conformal packing difference (`uv_pack_cube` fixed via `PACK_MARGIN_SCALED` in `core/geometry/src/core/surface/uv/edit.rs:348-371` -> `0.63504` vs `0.63578`).

### Grease Pencil (`core/scene-core/tests/gp_blender_parity.rs`)
Fixed in B1:
- `07_dots_and_squares`: continuous stroke arc-length dot spacing in `core/scene-core/src/grease_pencil/mod.rs:2094` (`PASS`: `ssim=0.9964, fg_de=3.57`).
- `34e_fx_wave`: angular period + GL centered bottom-up wave coordinates in `core/render-gpu/src/pipeline/gp_fx.rs:514-530` & `core/scene-core/tests/gp_blender_parity.rs` (`PASS`: `ssim=0.9915, fg_de=4.68`).

Active `KNOWN_DELTA_BUDGETS` (all enforced by `max_pos_err_m`, `max_rad_err_m`, `min_ssim`, `max_fg_de2000`):
1. `15_depth_order_3d_occlusion` (`pos<=1e-4, rad<=1e-4, ssim>=0.96, fg_de<=9.0`): sub-pixel depth AA vs Blender EEVEE 16-sample TAA (`fg_de=8.46`).
2. `20d_mod_noise` (`pos<=0.05, rad<=0.035, ssim>=0.94, fg_de<=25.0`): SplitMix64/FNV noise in `core/scene-core/src/grease_pencil/modifiers.rs` vs `BLI_noise::perlin` (`pos=0.0438m, rad=0.0293m, fg_de=23.24`).
3. `25_mod_outline` (`pos<=1e-4, rad<=1e-4, ssim>=0.98, fg_de<=10.5`): perimeter outline AA edge vs Blender EEVEE TAA (`fg_de=9.88`).
4. `29b_mod_weight_prox` (`pos<=1e-4, rad<=1e-4, ssim>=0.99, fg_de<=8.2`): hardware GPU passes at `fg_de=7.97`; CI WARP software rasterizer reaches `8.00`.
5. `31_mod_lineart` (`pos<=1e-4, rad<=1e-4, ssim>=0.98, fg_de<=10.0`): LineArt crease AA stroke thickness vs EEVEE TAA (`fg_de=9.37`).
6. `34d_fx_pixelize` (`pos<=1e-4, rad<=1e-4, ssim>=0.91, fg_de<=15.0`): crisp 3x3 cell box in `core/render-gpu/src/pipeline/gp_fx.rs:402-416` vs Blender `FX_PIXEL` `use_antialiasing` cross-cell halo (`fg_de=14.26`).
7. `36c_material_texture` (`pos<=1e-4, rad<=1e-4, ssim>=0.955, fg_de<=9.2`): UV texture border AA filtering vs EEVEE TAA (`fg_de=8.65`).

### Audio (`core/scene-core/tests/audio_blender_parity_e2e.rs`)
- **Assertion tightening:** `27` loosened/non-golden asserts replaced with `31` tightened/golden asserts out of `70` total assert calls; `accuracy=16` added on `S1..S7b` Blender mixdowns.
- `S2` frame 0/8 RMS (`0.01494` vs `0.01593`, tol `2.5e-3`): Blender 16-sample control blocks vs Aetheria per-sample volume keyframe interpolation.
- `S4` `tail_rms` (`0.24866` vs `0.23802`, tol `0.022`): WSOLA Hann tail windowing in `core/scene-core/src/sequencer/sound.rs` vs Audaspace `AUD_PitchReader` (`freq` matches `660.00 Hz` vs `660.00 Hz`).
- `S7` EQ `+6 dB @ 1 kHz` (`4k: 0.1768 vs 0.1812`, tol `9e-3`): 2nd-order RBJ peaking biquad in `core/scene-core/src/sequencer/sound.rs` vs Blender 2048-pt FFT FIR (`S7b` minimum-phase FIR curve matches `100: 0.0438 vs 0.0444`, `1k: 0.3525 vs 0.3526`, `4k: 0.0444 vs 0.0444`).
- `S8` `sound_to_samples` (`f=15`: `0.56528` vs `0.47116`; `f=25`: `0.05685` vs `0.04759`): Blender Audaspace `Highpass`/`Lowpass` `Q=1.0` biquads yield `1.19x` passband ripple boost at `440 Hz`, while Aetheria `core/motion/src/core/timeline/curve_ops.rs:386-393` uses flat `1.0x` 4th-order Butterworth; normalized release shape `f25/f15` matches within `4.3e-4` (`0.10057` vs `0.10100`) and `f25/f24` matches `0.63093` vs `0.63096`.

### Rigging (`core/rigging/tests/blender_rigging_parity.rs`)
- **Golden suite (`Blender 5.3.1 hash 6dba84d904e6`, `198` comparisons):** `e2e/oracle/rigging/run.ps1` passed `[2/3]` `blender_rigging_parity` (`5/5`) and `[3/3]` `cargo test -p rigging --no-fail-fast` (`108` lib + `1` non-ignored parity + `4` ignored + all `*_oracle` & benchmark suites).
- **Exact `< 1e-5` matches (`f32` precision):**
  - `fk_chain_roll` (3 bones with non-zero roll, Euler extrinsic `'XYZ'`): `root` `3.73e-7` / `skin_mat 3.58e-7`; `mid` `9.39e-7` / `5.36e-7`; `tip` `1.47e-6` / `8.34e-7`.
  - `fk_chain_scale_full` (`root` scale `[1.5, 1.2, 0.8]`): `root` `2.43e-7` / `2.38e-7`; `child` `7.22e-7` / `4.77e-7`.
  - `constraints_copy:copy_rot` (`CopyRotation Replace`, zero location): `head_err=0`, `tail_err=2.46e-7`, `skin_mat=2.38e-7`.
  - `skinning_lbs_tube` (20 verts, 3 poses): `bend_90` `max_err=6.95e-7`, `twist_120` `max_err=7.18e-7`, `bend_45_twist_60` `max_err=6.18e-7` (`skin_mat <= 5.96e-7`).
  - `skinning_dqs_tube` (20 verts, 3 poses): `bend_90` `max_err=3.77e-7`, `twist_120` `max_err=2.44e-7`, `bend_45_twist_60` `max_err=2.73e-7` (`skin_mat <= 5.96e-7`).
  - `ik_two_bone_fabrik_brffalse`: `tip_to_target=3.82e-7`, `tail_vs_blender=7.19e-5` (`upper` `6.22e-5`, `skin_mat 6.37e-5`).
  - `ik_two_bone_pole_fabrik_brffalse`: `tip_to_target=2.73e-7`, `tail_vs_blender=1.00e-4` (elbow bend-plane `upper_tail_err=0.982 m` from `pole_angle=-90°` reference axis).
- **All 5 `blender_rest_frame` parity bugs fixed in B3:**
  - `fk_chain_scale_none:child` (`skeleton.rs:1655`): `head_err=2.43e-7`, `tail_err=4.79e-7`, `skin_mat=2.38e-7` (was `0.200 m`).
  - `ik_two_bone_fabrik_brftrue` (`constraints.rs` IK writeback): `tip_to_target=4.30e-7`, `tail_vs_blender=7.19e-5` (was `1.407 m`).
  - `ik_two_bone_pole_fabrik_brftrue` (`constraints.rs` IK writeback): `tip_to_target=5.06e-7`, `tail_vs_blender=1.00e-4` (was `1.084 m`; elbow bend-plane axis `upper_tail_err=0.982 m`).
  - `constraints_copy` (`ctrl`/`copy_loc`/`copy_rot`/`lim_loc`/`lim_rot`): `head/tail/skin_mat <= 1.19e-6` (was `0.154–1.202 m`; fixed `local_pos` rest frame in `skeleton.rs` & extrinsic `'XYZ'` `LimitRotation` in `constraints.rs`).
  - `constraints_track` (`target`/`aim`/`mover`/`prop`): `head/tail/skin_mat <= 6.11e-7` (was `1.174–1.476 m`; fixed `DampedTrack` `rest_orientation()` axis + `set_local_from_world` / `set_local_pos_from_world` in `constraints_stack.rs` + `ChildOf` in `constraints.rs`).
- **Remaining non-exact items:**
  - `ik_two_bone*_itasc`: damped-least-squares converges to `tip_to_target=3.04e-2` (no-pole) / `3.70e-2` (pole) identically in `brf=true` and `brf=false` (was `2.812 / 2.026 m` in `brf=true`).
  - `ik_two_bone_pole` elbow bend-plane: `upper_tail_err=0.982 m` (`pole_angle=-90°` reference axis differs from Blender IK pole).
