# Aetheria Universal Motion Visual Regression Suite

Permanent benchmark suite covering all 11 mandatory workflows for **Area 8 (Visual Quality Regression)**:

| # | Scene JSON | Coverage | Backends Verified |
|---|---|---|---|
| 01 | `scenes/01_character_walk.json` | Character Walk (locomotion, foot contact, drift, ground penetration) | `aetheria-rig` (`NprV2`) |
| 02 | `scenes/02_character_gesture.json` | Character Gesture (layer overlay, arm IK, angular spring, `qaV2`) | `aetheria-motion` + `aetheria-rig` (`NprV2`) |
| 03 | `scenes/03_character_interaction.json` | Character Interaction (grab, carry, release, post-release pose persist, hand contact) | `aetheria-motion` + `aetheria-rig` (`NprV2`) |
| 04 | `scenes/04_object_animation.json` | Object Animation (shortest-path SLERP, scale, arc-length path continuity) | `aetheria-motion` + `aetheria-rig` (`NprV2`) |
| 05 | `scenes/05_camera_movement.json` | Camera Movement (orbit, target tracking, eased FOV & distance) | `aetheria-motion` + `aetheria-rig` (`NprV2`) |
| 06 | `scenes/06_motion_graphics_2d.json` | 2D Motion Graphics (Text reveal + Shape pop) | `universal_interpreter` + Chromium (`window.AM`) |
| 07 | `scenes/07_svg_animation.json` | SVG Animation (`svg.drawProgress`, vector rotation & scale) | `universal_interpreter` + Chromium (`window.AM`) |
| 08 | `scenes/08_html_animation.json` | HTML Animation (DOM translate, scale, opacity) | `universal_interpreter` + Chromium (`window.AM`) |
| 09 | `scenes/09_effects.json` | Effects (`NprV3` shader + CPU `composite_effects_rgba` + Chromium blur) | `aetheria-rig` (`NprV3`) + `aetheria-motion` + Chromium |
| 10 | `scenes/10_multi_domain.json` | Multi-Domain Sync (24/30/60fps determinism + synchronized domains) | `aetheria-motion` + `aetheria-rig` + Chromium |
| 11 | `scenes/11_complex_composition.json` | Complex Composition (all systems simultaneously, multi-res, smoothness, perf) | `aetheria-motion` + `aetheria-rig` (`NprV3`) + Chromium |

## Commands

Verify against baselines (and write per-commit report in `scratch/visual-regression-report.{md,json}`):

```bash
node scripts/run-visual-regression.mjs
```

Intentional visual change baseline refresh (only when verified visually):

```bash
node scripts/run-visual-regression.mjs --update-baselines
```

Threshold rules live in `tolerance.json`.
