# Character Sheet to Animatable 3D — Implementation Report (P0–P3)

**Status:** Implemented & verified on `main` (`aetheria-rig`, `aetheria-engine`, and headless `wgpu` E2E pipeline)
**Related Specs:**
- [CHARACTER-SHEET-TO-ANIMATABLE-3D.md](CHARACTER-SHEET-TO-ANIMATABLE-3D.md)
- [RASTER-TO-360-IMPLEMENTATION-REPORT.md](RASTER-TO-360-IMPLEMENTATION-REPORT.md)

---

## 1. Delivered Modules & Capabilities

| Item | Deliverable | Key Capabilities | File(s) |
| :--- | :--- | :--- | :--- |
| **P0 — Multi-View Sheet Splitter** | `split_character_sheet` & `rig_studio(action: "sheet_split")` | Auto-keys studio/corner backgrounds (+ enclosed flat holes), strips caption text & faint drop shadows, clusters optional disconnected props (`separateProps`), aligns feet baseline (`0.00 px` drift) & body height (`0.00%` variance), computes torso spine `centerlineXNorm` unaffected by side props, emits normalized `views/*.png`, `sheet_views_preview.png`, & `views.json` (`aetheria.sheet_split.v1`). | [sheet_split.rs](../../../core/aetheria-rig/src/sheet_split.rs), [rig_studio.rs](../../../core/aetheria-engine/src/tool/rig_studio.rs) |
| **P1 — Visual Hull Alignment, Auto-Mirror & IoU QA** | Centerline alignment, `autoMirror`, & `evaluate_visual_hull_view_iou` | Uses `prepare_keyed_cropped_rgba_with_offset` + `centerline_x_norm` so asymmetric props never skew torso axis; `autoMirror: true` fills missing `225°/270°/315°` angles by mirroring `135°/90°/45°` views; `rig_studio(action: "visual_hull")` accepts `manifestPath` directly and reports per-view orthographic silhouette IoU (`silhouetteQa`). | [visual_hull.rs](../../../core/aetheria-rig/src/visual_hull.rs), [sdf_extrude.rs](../../../core/aetheria-rig/src/sdf_extrude.rs), [rig_studio.rs](../../../core/aetheria-engine/src/tool/rig_studio.rs) |
| **P2 — Skinned Humanoid Rig Bridge (`.glb`)** | `auto_rig_mesh_to_glb` & `rig_studio(action: "auto_rig_hull")` + Blender script | Fits 19 VRM-named humanoid joints (`hips`..`rightFoot`) to static `.glb` height & shoulder/A-pose arm angle, computes anatomical-zone normalized `JOINTS_0` / `WEIGHTS_0` skin weights (`max 4` influences, sum `1.0`, rigid foot/hemisphere/back-cape guards), writes skinned binary `.glb` playable directly via `actors[].modelPath` in `rig-film.json` with zero external tools. Also provides optional headless Blender bridge script. | [auto_rig_hull.rs](../../../core/aetheria-rig/src/auto_rig_hull.rs), [rig_visual_hull_template.py](../../../scripts/blender/rig_visual_hull_template.py), [rig_studio.rs](../../../core/aetheria-engine/src/tool/rig_studio.rs) |
| **P3 — 5-View 2.5D Cutout Rigging** | `CutoutViewsSpec.three_quarter_back` & 5-sector swapping | Adds `threeQuarterBack` (`three_quarter_back`) view slot + 5-way `cos_facing` sector selector (`0°, 45°, 90°, 135°, 180°`) and `rig_studio(action: "cutout_bind", view: "three_quarter_back")` schema support while remaining backwards-compatible with 1/2/3/4-view rigs. | [cutout_rig.rs](../../../core/aetheria-rig/src/cutout_rig.rs), [rig_studio.rs](../../../core/aetheria-engine/src/tool/rig_studio.rs) |

---

## 2. Measured Pipeline Results (Headless Engine E2E)

Verified end-to-end against a 5-view (`0°, 45°, 90°, 135°, 180°`) turnaround sheet with varied per-view crop offsets, caption strips, and a detached prop:

1. **`sheet_split`**: Split into `5` calibrated PNG views (`front`, `three_quarter_front`, `side`, `three_quarter_back`, `back`), extracted `1` disconnected prop, measured `maxBodyHeightVariancePct = 0%`, `maxBaselineDriftPx = 0 px`.
2. **`visual_hull` (`manifestPath`, `autoMirror: true`)**: Automatically synthesized `[315°, 270°, 225°]` back-half views (`8` total views), producing `7,755` vertices / `11,348` triangles with `meanSilhouetteIou = 0.882` (`minSilhouetteIou = 0.842`, `0°/180° = 0.938`).
3. **`auto_rig_hull`**: Bound `19` VRM humanoid joints (`maxWeightSumErr = 2.38e-7`), loaded cleanly via `LoadedGltfModel::load_from_bytes`, and animated through `RigScene` (`controlRigKeys` 360° turn + arm wave + leg step) on headless `wgpu`.

---

## 3. Honest Capability Matrix

| Output Tier | Engine Representation | 360° Camera Orbit | Independent Limb Articulation | Notes |
| :--- | :--- | :--- | :--- | :--- |
| **Tier 1 (`cutout_rig`)** | Multi-angle layered 2.5D cards (`front`, `three_quarter`, `side`, `three_quarter_back`, `back`) | Discrete sector snap | Yes (per-part `target` bone + DQS skinning) | Crisp original hand-drawn line art; no true back/side occlusion parallax inside one sector |
| **Tier 2 (`visual_hull`)** | Watertight static surface-nets `.glb` + multi-view texture atlas | Yes (continuous 360°) | No (rigid prop until rigged) | Accurate exterior silhouette (`0.84–0.94` IoU); concavities bounded by convex visual hull |
| **Tier 3 (`auto_rig_hull` / Blender bridge)** | Skinned 19-bone humanoid `.glb` (`JOINTS_0` / `WEIGHTS_0`) | Yes (continuous 360°) | Yes (`RigScene` FK/IK + `controlRigKeys` + `AnimationState`) | Cleanest elbow/shoulder separation requires open A/T-pose input sheets; arms-down sheets trade seam stretch |

---

## 4. Re-Verification on `autonomy/docs-closure` (`T006`)

- `cargo test -p aetheria-rig --lib -- visual_hull sdf_extrude sheet_split auto_rig_hull cutout_rig turnaround_bake decal_paint raster_vectorize` -> **24 passed; 0 failed**.
- `cargo test -p aetheria-engine --lib -- image_to_3d rig_blueprint_cmds rig_studio` -> **5 passed; 0 failed**.
- **Scope Honesty:** Measured tests run on deterministic synthetic/mock fixtures; real owner-provided turnaround sheets (`scratch/refs/<id>-sheet.png`) remain tracked under `T013` (`BLOCKED`).
