# Aetheria Native 3D Motion & Pipeline Regression Suite

Benchmark scene fixtures and tolerances for Aetheria's native 6-engine 3D pipeline (**Sculta/Forma** geometry, **Hullyeah** mesh conditioning, **BoneDry / Rig Core** skeleton/IK/skinning, **Jolteon** spatial BVH / CPU OpenPBR, **Motion Core** motion & physics, **Material Core** material graph & baking, and **Aetheria Render** `wgpu`/WGSL).

> Retired 2D/HTML/SVG/Chromium (`window.AM`, `universal_interpreter`, `aetheria-motion`, `aetheria-rig`) benchmark scenes and web baselines have been removed.

## Active Native 3D Regression Suites

Executed via `scripts/run-visual-regression.mjs`:

1. `cargo test -p motion-core` — Motion Core determinism, locomotion, physics, and XPBD regression tests (skippable via `AETHERIA_VISUAL_SKIP_MOTION=1` when already covered by the workspace test job).
2. `cargo test -p aetheria-engine --test runtime_authority_and_character_benchmark_e2e --test unified_kernel_e2e --test universal_pipeline_e2e` — End-to-end 6-engine runtime authority, character quality benchmark, unified kernel, and universal pipeline suites.

## Retained 3D Scene Fixtures (`scenes/` & `baselines/rig/`)

| # | Scene JSON | Coverage | Native 3D Engines Covered |
|---|---|---|---|
| 01 | `scenes/01_character_walk.json` | Character Walk (locomotion, foot contact, drift, ground penetration) | `motion-core` + `rig-core` + `aetheria-render` |
| 02 | `scenes/02_character_gesture.json` | Character Gesture (layer overlay, arm IK, angular spring) | `motion-core` + `rig-core` + `aetheria-render` |
| 03 | `scenes/03_character_interaction.json` | Character Interaction (grab, carry, release, hand contact) | `motion-core` + `rig-core` + `aetheria-render` |
| 04 | `scenes/04_object_animation.json` | Object Animation (SLERP rotation, scale, arc-length path continuity) | `motion-core` + `aetheria-render` |
| 05 | `scenes/05_camera_movement.json` | Camera Movement (orbit, target tracking, eased FOV & distance) | `motion-core` + `aetheria-render` |
| 09 | `scenes/09_effects.json` | Stylized Shading & Post-FX (anime toon / rim / outline / bloom) | `material-core` + `aetheria-render` |
| 10 | `scenes/10_multi_domain.json` | Multi-Domain Sync (24/30/60fps determinism across subsystems) | `motion-core` + `rig-core` + `aetheria-engine` |
| 11 | `scenes/11_complex_composition.json` | Complex Composition (full 6-engine scene composition & export) | `aetheria-engine` (6-engine UnifiedScene) |

## Command

Run the native 3D regression suite and write `scratch/visual-regression-report.json`:

```bash
node scripts/run-visual-regression.mjs
```

Tolerance thresholds live in `tolerance.json`.
