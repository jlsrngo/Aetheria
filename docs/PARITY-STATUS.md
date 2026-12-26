# Aetheria vs. Blender 5.3.1 Parity Status

> Reference oracle: **Blender 5.3.1** (`hash 6dba84d904e6`), cached/verified via `scripts/ensure-blender-bin.mjs` (Windows SHA256 `7545c1e6e505...`, Linux SHA256 `32949925325b...`). Unified runner: `node scripts/run-oracle.mjs <domain|all>`.
> Last updated in parity batches **B2-B5** (B2 physics, B3 rigging, B4 rendering, B5 shading) and cross-platform CI (**PROMPT-45**).

---

## Summary by Domain

| Domain | Oracle Gate / Suite | Status (B1) | Observed Metrics |
|---|---|---|---|
| **Geometry** | `cargo test -p geometry --test blender_golden -- --ignored` (`scripts/generate-blender-golden.py`) | **Verified (33/33)** | `33 passed; 0 failed` (`< 1e-6` exact vertex parity on `bevel_all`, `bevel_width`, `bevel_depth`, `solidify`, `extrude`, `inset`, `poke`, `triangulate`, `beautify_area`, `subsurf_l1/l2`, `smooth_1/3`, `convex_hull`, `dual_mesh`, `deform_stretch_z`, `lattice_corner`, `cast_sphere_05`, `edgesplit_sphere`, `gn_mesh_cube_sub3`, etc.; 8 Blender→Aetheria + 7 Aetheria→Blender IO roundtrips). |
| **Grease Pencil** | `cargo test -p scene-core --test gp_blender_parity` (`benchmarks/gp_parity/generate_blender_gp_fixtures.py`) | **Verified (54 PASS / 5 Budgeted PARTIAL / 0 FAIL / 0 GAP)** | `59` scenarios (`54 PASS` including `07_dots_and_squares` `ssim=0.9964`, `34e_fx_wave` `ssim=0.9915 fg_de=4.68`, and `20d_mod_noise` `< 1e-6` exact via `material::bli_hash_int_*`); `5` remaining EEVEE-TAA scenarios gated by explicit per-scenario `KnownDeltaBudget` bounds. |
| **Audio & Loudness** | `cargo test -p scene-core --test audio_blender_parity_e2e -- --include-ignored` | **Blender VSE/Audaspace Verified; S9 FFmpeg CI-Only locally** | `5/5` Rust/Python/UnifiedScene & live Blender 5.3.1 suites passed (`11` Blender VSE/3D Speaker scenarios with `mixdown(accuracy=16)`). `audio_e2e_s9_ffmpeg_twopass_loudnorm_preserves_stereo_channels` failed locally due to missing `ffmpeg.exe` (`#[ignore]`; executed in CI `audio-blender-parity`). |
| **Physics** | `cargo test -p motion --test blender_physics_parity -- --include-ignored` (`scripts/generate-blender-physics-golden.py`, `node scripts/run-oracle.mjs physics`) | **Partial (tight on RB/Wind/Ocean-scale/Smoke/Vortex/SoftBody/Cloth-final/Hair; deltas on DynamicPaint/Liquid/Ocean-RMS)** | RB freefall `0.00371 m`; RB stack `0.00478 m`; Wind `0.00000`; Ocean `scale_ratio` `0.00000`; Smoke f20 `0.00064 m`; Vortex f30 `max_pos_err=0.02102 m` (`r=1.13114` vs `1.12338`); **SoftBody goal=0.5 `avg_y 1.89051` vs `1.86594` (`max_d 0.02458`, was `0.32771`)**; **Cloth f45 (PR #90 merged, verified Linux 5.3.1):** `avg_y 0.4937` vs `0.4981` (`Δ=0.0044 m`, `max_d 0.1041`, was `0.3034`), `min_dist 0.3583` vs `0.3870`; **Hair BVH f30 (PR #89 merged, verified Linux 5.3.1):** `avg_tip_y 1.0281` vs `1.0086` (`Δ=0.0195 m`, was `1.5881`), `min_dist 0.2874` vs `0.3123`; **Deltas:** Dynamic Paint `[-0.12, 0.027]` vs `[-0.241, 0.078]`; Ocean `rms_h(t=0) 0.870` vs `0.699`; Liquid `com_y 0.124` vs `0.250`. |
| **Rigging** | `cargo test -p rigging --test blender_rigging_parity -- --include-ignored` (`scripts/generate-blender-rigging-golden.py`, `node scripts/run-oracle.mjs rigging`) | **Verified (`5/5` parity, `198` golden checks — `< 1e-5` exact)** | All 5 B3 `blender_rest_frame` bugs fixed: `< 1e-5` exact parity on `fk_chain_roll` (`1.47e-6`), `fk_chain_scale_full` (`7.22e-7`), `fk_chain_scale_none` (`4.79e-7`), `ctrl`/`copy_loc`/`copy_rot`/`lim_loc`/`lim_rot` (`<= 1.19e-6`), `DampedTrack`/`mover`/`ChildOf` (`<= 6.11e-7`), LBS (`<= 7.18e-7`), DQS (`<= 3.77e-7`), and `FABRIK` IK reach (`4.30e-7` / `5.06e-7`, `tail_vs_blender <= 1.00e-4`). Remaining documented differences: `Itasc` DLS reach (`3.04e-2` / `3.70e-2`) and `pole_angle` bend-plane reference axis (`upper_tail_err=0.982 m`). |
| **Rendering** | `cargo test -p render-cpu --test blender_rendering_parity -- --include-ignored` (`scripts/generate-blender-rendering-golden.py`, `node scripts/run-oracle.mjs rendering`) | **Verified (`3/3` Cycles CPU scenes, `128×128 @ 64 spp`)** | `01_emissive_and_diffuse_point`: `RMSE=0.01230 SSIM=0.98021 mean_dE=0.542`; `02_sun_and_three_materials`: `RMSE=0.00603 SSIM=0.99449 mean_dE=0.644`; `03_two_point_lights_cornell`: `RMSE=0.01967 SSIM=0.86958 mean_dE=2.233` (`mean_lum=0.5205` vs `0.5234`). |
| **Shading** | `cargo test -p material --test blender_shading_golden -- --include-ignored` (`scripts/generate-blender-shading-golden.py`, `node scripts/run-oracle.mjs shading`) | **Verified (`2/2`, `720` live shader checks); WGSL gaps marked unsupported** | `36/39` exact-math node checks `< 3e-5` (incl. `gradient` `<= 5.96e-8`, `mix` `<= 1.19e-7`, `vec_math` incl. fixed `REFLECT` `<= 2.98e-7`, `math` `<= 1.38e-5`, `color_ramp` `1.31e-6`, `blackbody` `2.62e-6`). Documented deltas: `map_range:STEPPED` (`0.700`), `wavelength` (`1.491`), `noise_3d`/`voronoi` (distinct hash). WGSL `Noise`/`Bevel`/`Nishita Sky` explicitly rejected `[CHECK]` (**tidak didukung**). |

---

## CI Enforcement (`.github/workflows/ci.yml` + `scripts/gate-plan.mjs`)

- `changes` emits path-filtered outputs `gp`, `geometry_blender`, `audio_blender`, `physics_blender`, `rigging_blender`, `rendering_blender`, and `shading_blender`.
- `ci-gate` requires `[changes, scripts-check, rust-tests, linux-check, engine-build, grease-pencil-blender-parity, geometry-blender-parity, audio-blender-parity, physics-blender-parity, rigging-blender-parity, rendering-blender-parity, shading-blender-parity]` and fails if any job status is not `success` or `skipped`.
- `linux-check` runs on `ubuntu-latest` with Rust `1.100.0` (from `rust-toolchain.toml`), installs GPUI/studio-host/Vulkan dev packages plus `mesa-vulkan-drivers libvulkan1`, and executes `cargo check --workspace --tests` and platform-aware unit tests (`path_guard`, `test_check_allowed_path`).
- `rust-tests` `preflight` also enforces `cargo clippy --workspace --all-targets -- -D clippy::allow_attributes -D clippy::allow_attributes_without_reason -D unfulfilled_lint_expectations` and `node scripts/check-file-size.mjs`.
- `geometry-blender-parity`: installs SHA256-verified Blender 5.3.1, generates `blender_golden.json`, and runs `cargo test -p geometry --test blender_golden -- --ignored --nocapture`.
- `audio-blender-parity`: installs SHA256-verified Blender 5.3.1, Python 3.12, and pinned FFmpeg (`autobuild-2026-12-24-14-01` / `ffmpeg-N-130659-g2e805fa820` with SHA256), and runs `cargo test -p scene-core --test audio_blender_parity_e2e -- --include-ignored --nocapture`.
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
Fixed in B1 & B2:
- `07_dots_and_squares`: continuous stroke arc-length dot spacing in `core/scene-core/src/grease_pencil/mod.rs:2094` (`PASS`: `ssim=0.9964, fg_de=3.57`).
- `34e_fx_wave`: angular period + GL centered bottom-up wave coordinates in `core/render-gpu/src/pipeline/gp_fx.rs:514-530` & `core/scene-core/tests/gp_blender_parity.rs` (`PASS`: `ssim=0.9915, fg_de=4.68`).
- `20d_mod_noise`: ported Blender 5.3.1 `MOD_grease_pencil_noise.cc` / `BLI_hash_c.hh` (`BLI_hash_int_2d`, `BLI_hash_int_01`, `BLI_hash_string`) into single-owner `core/material/src/core/synthesis/noise3d.rs` and extracted `core/scene-core/src/grease_pencil/noise_modifier.rs` (`<= 1e-6` exact across all 17 points; removed from `KNOWN_DELTA_BUDGETS`).

Active `KNOWN_DELTA_BUDGETS` (all enforced by `max_pos_err_m`, `max_rad_err_m`, `min_ssim`, `max_fg_de2000`):
1. `15_depth_order_3d_occlusion` (`pos<=1e-4, rad<=1e-4, ssim>=0.96, fg_de<=9.0`): sub-pixel depth AA vs Blender EEVEE 16-sample TAA (`fg_de=8.46`).
2. `25_mod_outline` (`pos<=1e-4, rad<=1e-4, ssim>=0.98, fg_de<=10.5`): perimeter outline AA edge vs Blender EEVEE TAA (`fg_de=9.88`).
3. `29b_mod_weight_prox` (`pos<=1e-4, rad<=1e-4, ssim>=0.99, fg_de<=8.2`): hardware GPU passes at `fg_de=7.97`; CI WARP software rasterizer reaches `8.00`.
4. `31_mod_lineart` (`pos<=1e-4, rad<=1e-4, ssim>=0.98, fg_de<=10.0`): LineArt crease AA stroke thickness vs EEVEE TAA (`fg_de=9.37`).
5. `34d_fx_pixelize` (`pos<=1e-4, rad<=1e-4, ssim>=0.91, fg_de<=15.0`): crisp 3x3 cell box in `core/render-gpu/src/pipeline/gp_fx.rs:402-416` vs Blender `FX_PIXEL` `use_antialiasing` cross-cell halo (`fg_de=14.26`).
6. `36c_material_texture` (`pos<=1e-4, rad<=1e-4, ssim>=0.955, fg_de<=9.2`): UV texture border AA filtering vs EEVEE TAA (`fg_de=8.65`).

### Audio (`core/scene-core/tests/audio_blender_parity_e2e.rs`)
- **Assertion tightening:** `27` loosened/non-golden asserts replaced with `31` tightened/golden asserts out of `70` total assert calls; `accuracy=16` added on `S1..S7b` Blender mixdowns.
- `S2` frame 0/8 RMS (`0.01494` vs `0.01593`, tol `2.5e-3`): Blender 16-sample control blocks vs Aetheria per-sample volume keyframe interpolation.
- `S4` `tail_rms` (`0.24866` vs `0.23802`, tol `0.022`): WSOLA Hann tail windowing in `core/scene-core/src/sequencer/sound.rs` vs Audaspace `AUD_PitchReader` (`freq` matches `660.00 Hz` vs `660.00 Hz`).
- `S7` EQ `+6 dB @ 1 kHz` (`4k: 0.1768 vs 0.1812`, tol `9e-3`): 2nd-order RBJ peaking biquad in `core/scene-core/src/sequencer/sound.rs` vs Blender 2048-pt FFT FIR (`S7b` minimum-phase FIR curve matches `100: 0.0438 vs 0.0444`, `1k: 0.3525 vs 0.3526`, `4k: 0.0444 vs 0.0444`).
- `S8` `sound_to_samples` (`f=15`: `0.56528` vs `0.47116`; `f=25`: `0.05685` vs `0.04759`): Blender Audaspace `Highpass`/`Lowpass` `Q=1.0` biquads yield `1.19x` passband ripple boost at `440 Hz`, while Aetheria `core/motion/src/core/timeline/curve_ops.rs:386-393` uses flat `1.0x` 4th-order Butterworth; normalized release shape `f25/f15` matches within `4.3e-4` (`0.10057` vs `0.10100`) and `f25/f24` matches `0.63093` vs `0.63096`.

### Physics (`core/motion/tests/blender_physics_parity.rs`)
- **Status: Partial** (`7 passed; 0 failed` as smoke/budget checks, **NOT** tight numerical parity across all solvers; kernel changes require human Before-vs-After sign-off per `docs/ACCEPTANCE.md`).
- **Reachability audit (`core/scene-core` `UnifiedScene`):**
  - All 7 solver families are now wired into `UnifiedScene`: `cloth`, `hair`/`particle_hair`, `softbody`, `volume_sim` (`smoke`/`fire`), `ocean_sims`, `liquid_sims`, and `dynamic_paint_canvases` (via `attach_*` / `step_*` / `simulate_*` in `core/scene-core/src/unified_scene/physics.rs`).
- **Per-scenario delta table (`Blender 5.3.1 hash 6dba84d904e6`, `e2e/oracle/physics/run.ps1`):**

| Scenario | Ours | Blender 5.3.1 | Delta | Classification |
|---|---:|---:|---:|---|
| RB freefall `f30` | `8.77338` | `8.76966` | `0.00371 m` | Tight match |
| RB 5-box stack `f90` | `3.59521` | `3.59998` | `0.00478 m` | Tight match |
| Wind Plane `+X` | `12.00000` | `12.00000` | `0.00000` | Exact |
| Ocean `scale_ratio` | `1.50000` | `1.50000` | `0.00000` | Exact |
| Smoke `f20` | `0.43385` | `0.43449` | `0.00064 m` | Tight match (unreachable) |
| Vortex Point `f30` | `[0.9307, 0.6429, 0]` | `[0.9352, 0.6223, 0]` | `max_pos_err=0.02102 m` | Known delta (`force_fields.rs`) |
| RB CCD Thin Wall | `-1.5364` (stopped) | `3.6800` (tunneled) | Engine diff | Known engine diff (Jolt CCD vs Bullet `substeps=10`) |
| SoftBody `goal=0.5` | `avg_y=1.89051` | `avg_y=1.86594` | `max_d=0.02458` | Tight match (was `0.32771`; calibrated in `softbody.rs` vs `softbody.cc`) |
| Cloth `f45` | `avg_y=0.4698` | `avg_y=0.4981` | `max_d=0.3034` | **Large delta** (reachable) |
| Hair BVH `f30` | `tip_y=1.5881` | `tip_y=1.0086` | `0.5795 m` (`min_dist` `0.0127`) | **Large delta** (reachable) |
| Dynamic Paint Wave | `[-0.12000, 0.02717]` | `[-0.24108, 0.07821]` | Range mismatch | Large delta (unreachable; `dynamicpaint.rs:21`) |
| Ocean `rms_h(t=0)` | `0.87000` | `0.69899` | `0.17101` | Large delta (unreachable) |
| Liquid `f36` `com_y` | `0.1241` | `0.2498` | `0.1257 m` | Large delta (unreachable) |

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

### Rendering (`core/render-cpu/tests/blender_rendering_parity.rs`)
- **Engine choice:** **Blender 5.3.1 Cycles CPU** (`device='CPU'`, `use_denoising=False`, `view_transform='Standard'`, `look='None'`, `exposure=0.0`, `128×128`, `64 spp`, `max_bounces=4`) paired against Aetheria `render-cpu` (`RenderEngineKind::Path`, `ToneMapper::Standard`, `DenoiseMode::Off`) because both are pure-CPU Z-up physical path tracers with identical watt power normalization and zero GPU driver/WARP variance.
- **Pixel metrics (exact `gp_blender_parity` RMSE / 8×8 Gaussian SSIM / CIEDE2000 ΔE):**
  - Against single-seed `64 spp` ref: `01`: `RMSE=0.01230 SSIM=0.98021 mean_dE=0.542`; `02`: `RMSE=0.00603 SSIM=0.99449 mean_dE=0.644`; `03`: `RMSE=0.01967 SSIM=0.86958 mean_dE=2.233`.
  - Against **4-seed averaged `256 spp` Blender 5.3.1 ref** (`seeds=[42,7,13,99]`, `sigma_ours≈sigma_ref_64`):
    - `01_emissive_and_diffuse_point`: `pair_RMSE=0.00915`, `sigma_ref=0.00324`, `RMSE=0.01057`, `SSIM=0.98944`, `mean_dE=0.456`, `p95_dE=1.474`, `max_dE=37.128`, `mean_lum=0.2378` vs `0.2383`, **isolated bias ≈ `0.00771`**.
    - `02_sun_and_three_materials`: `pair_RMSE=0.00407`, `sigma_ref=0.00144`, `RMSE=0.00560`, `SSIM=0.99583`, `mean_dE=0.597`, `p95_dE=1.330`, `max_dE=12.065`, `mean_lum=0.5386` vs `0.5387`, **isolated bias ≈ `0.00458`**.
    - `03_two_point_lights_cornell`: `pair_RMSE=0.01378`, `sigma_ref=0.00487`, `RMSE=0.01799`, `SSIM=0.89488`, `mean_dE=1.949`, `p95_dE=5.452`, `max_dE=19.419`, `mean_lum=0.5205` vs `0.5235`, **isolated bias ≈ `0.01432`**.
- **Note:** `core/render-gpu` is covered by `cargo test -p render-gpu` in `e2e/oracle/rendering/run.ps1`; live Blender EEVEE vs GPU raster parity is not yet part of B4.

### Shading / Material (`core/material/tests/blender_shading_golden.rs`)
- **Live oracle:** `scripts/generate-blender-shading-golden.py` evaluates real Blender 5.3.1 C++ shader nodes via Cycles CPU (`view_transform='Raw'`, `OPEN_EXR` 32-bit float, `pixel_filter_type='BOX'`, `filter_width=0.01`, `16×4`, `samples=1`) across `720` comparisons.
- **Exact matches (`< 3e-5`):**
  - `math` (`12/12`): `ADD` `3.10e-6`, `SUB` `1.43e-6`, `MUL` `3.81e-6`, `DIV` `2.38e-7`, `POWER` `3.34e-6`, `SQRT` `7.15e-7`, `SINE` `1.25e-6`, `COSINE` `1.73e-6`, `MODULO` `5.96e-7`, `WRAP` `1.38e-5` (periodic modulo distance), `PINGPONG` `5.36e-7`, `SMOOTH_MIN` `8.94e-7`.
  - `vector_math` (`8/8`): `DOT`/`LEN`/`DIST`/`ADD`/`SUB` `5.96e-8`, `CROSS`/`NORM` `1.19e-7`, `REFLECT` **`2.98e-7`** (fixed missing `/ dot3(b, b)` in `core/material/src/core/graph/shader_math.rs:144-152`, was `0.978`).
  - `map_range`: `LINEAR` `5.96e-7`, `SMOOTHSTEP` `6.56e-7`, `SMOOTHERSTEP` `7.15e-7`.
  - `color_ramp:linear`: `1.31e-6`; `mix` (`MIX`/`MULTIPLY`/`SCREEN`/`OVERLAY`/`ADD`): `<= 1.19e-7`.
  - `util`: `rgb_to_bw` `2.83e-5`, `bright_contrast` `1.19e-7`, `gamma` `5.96e-8`, `blackbody` `2.62e-6`.
  - `gradient` (`7/7`): `LINEAR` `0.0`, `DIAGONAL` `0.0`, `QUADRATIC`/`EASING`/`RADIAL` `5.96e-8`, `QUADRATIC_SPHERE` `4.47e-8`, `SPHERICAL` `4.28e-8`.
- **Documented deltas:**
  - `map_range:STEPPED`: `max_err=0.700` (`eval_map_range` takes no `steps` parameter).
  - `wavelength`: `max_err=1.491` (raw `CIE_MATCH` -> sRGB without Cycles `~0.397x` spectral integral scale).
  - `noise_3d` (`max_err=0.42281`, mean `0.7456` vs `0.5308`), `voronoi_f1` (`max_err=0.45899`, mean `0.5017` vs `0.5570`), `voronoi_d2e` (`max_err=0.46310`, mean `0.1235` vs `0.1110`): distinct hash/lattice tables.
- **Explicitly unsupported in WGSL (`[CHECK]`, NOT equal):** `NodeOp::Noise`, `NodeOp::Bevel`, and `NodeOp::SkyTexture { model: Nishita }`.
