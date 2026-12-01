# Aetheria Rig Engine Contract (`RIG_API.md`)

Pure-Rust GPU rigging, biomechanics, physics, and MToon toon renderer (`aetheria-rig`).
**Lightweight Workflow (1 write + ≤ 2 verify calls per artifact):**
1. Inspect data-generated catalog once: `rig_studio({ action: "describe" })` (returns characters, modules by category, bones, `controlRigRanges`, stages, actions, fcurves, clips).
2. Write declarative JSON (`rig-film.json`, `*.motion.json`, or `*.profile.json`) in the active isolated workspace.
3. Verify numerically first (≤ 4 KiB JSON, zero image payload): `rig_studio({ action: "design_preview", specPath: "rig-film.json" })` — pass `includeImages: true` only when visual frames are needed, or call `rig_studio({ action: "qa", specPath: "rig-film.json" })`.
4. Export final MP4: `rig_studio({ action: "render", specPath: "rig-film.json", outputName: "<slug>.mp4" })`.

Unknown IDs (preset, hair/module, bone, palette slot, material, ease) always fail loudly with `[PERIKSA]` + valid options (no silent fallback).

---

## 1. `rig-film.json` (`RigFilmSpec`) — Complete Example

Supports `renderProfile` (`"npr_v2"` | `"legacy"`), `painterlyStrength` (`0.0..=1.0`), `.vrm`/`.glb` (`modelPath`, `modelProfile`, `variant`), procedural characters (`preset` + `styleOverride.palette`/`modules`, or custom `characterDef`/`inlineCharacterDef`), `controlRigKeys`, `timeline[].motionClip` (`*.motion.json`), `markerTrackPath`, `partSet`/`inlinePartSet` (`@palette.<slot>` & `spring`), `manualPoses`, `springBones`, and `audio.vo` WAV lip-sync.

```json
{
  "version": 1,
  "mode": "3d-stickman",
  "width": 540,
  "height": 960,
  "fps": 30,
  "renderProfile": "npr_v2",
  "painterlyStrength": 0.25,
  "stage": { "preset": "studio_putih" },
  "actors": [
    {
      "id": "hero",
      "preset": "aria",
      "styleOverride": {
        "palette": { "hair": "#3a2520", "shirt": "#2e5c8a" },
        "modules": { "hair": "ponytail" }
      },
      "controlRigKeys": [
        { "t": 0.0, "ease": "in_out_cubic", "crouch": 0.0, "armR": { "raise": 0.2, "bend": 0.2 } },
        { "t": 1.8, "ease": "in_out_cubic", "turnYawDeg": -90.0, "crouch": 0.4, "armR": { "raise": 0.85, "bend": 0.25 }, "legL": { "lift": 0.5, "forward": 0.4 } },
        { "t": 3.6, "ease": "in_out_cubic", "turnYawDeg": 0.0, "crouch": 0.0, "armR": { "raise": 0.2, "bend": 0.2 } }
      ]
    }
  ],
  "timeline": [
    { "t": [0.0, 3.6], "actor": "hero", "base": "idle", "expr": "neutral" }
  ],
  "camera": [
    { "t": [0.0, 3.6], "mode": "static", "eyePos": [0, 0.9, 2.6], "targetPos": [0, 0.85, 0], "fov": 34 }
  ]
}
```

### Limits & Rules (`[PERIKSA]`)
- Dimensions: `64..=3840`, `fps`: `1..=120`. All workspace paths must be relative (no `..` or absolute paths).
- Custom characters & clips: `actors[].characterDef` (`characters/*.json`) / `inlineCharacterDef` (`CharacterDef`, max `16` primitives, validated against catalog modules), `timeline[].motionClip` (`*.motion.json`), `actors[].modelProfile` (`*.profile.json`), and `actors[].variant` (`GltfVariantSpec` recolors + decals).
- `controlRigKeys`: strict 1-DOF elbow (`6°..132°`) & knee hinges, torso anti-clipping, grounded 2-Bone Foot IK when `leg.lift <= 0.02`. Ranges: `turnYawDeg` `[-180, 180]`, `crouch`/`jumpHeight` `[0, 1]`, `leanForward` `[-0.6, 1]`, `leanSide`/`chestTwist`/`hipSway` `[-1, 1]`, `headYaw` `[-65, 65]`, `headPitch` `[-38, 38]`, `headRoll` `[-30, 30]`.
- `markerTrackPath`: workspace-relative path to `markers.json` produced by `core/ref_extractor/marker_tracker.py` (13 anatomical markers).
- `partSet` / `inlinePartSet`: up to `24` procedural 3D parts (`box`, `sphere`, `capsule`, `lathe`, `sweep`) anchored to humanoid bones (or VRM joints when `modelPath` is set); supports `"color": "@palette.<slot>"` and `"spring": "hair" | "bowtie" | "secondary"`.

---

## 2. Custom Character (`CharacterDef` / `inlineCharacterDef`, `<= 6 KiB`)

Reuse valid catalog module IDs in `include` (`describe` lists modules) and add up to `16` primitive parts (`mesh`: `"sphere" | "box" | "limb"`; valid bones e.g. `Head`, `SpineUpper`, `HandR`, `Pelvis`, plus `"color": "@<slot>"`):

```json
{
  "version": 1,
  "id": "sora_chemist",
  "label": "Sora Chemist",
  "include": ["ponytail", "bowtie"],
  "glasses": "round",
  "palette": { "skin": "#fde2d4", "hair": "#2b4570", "shirt": "#f4f7fb", "pants": "#2c3545", "shoes": "#1f242d", "outline": "#1a1822", "accent": "#f5b700" },
  "primitives": [
    { "mesh": "box", "anchorBone": "SpineUpper", "offset": [0.08, 0.06, 0.11], "scale": [0.055, 0.035, 0.012], "color": "@accent" }
  ]
}
```

---

## 3. Reusable Motion Clip (`*.motion.json` — `MotionClipDef`)

Max `64 KiB`, `1..=256` monotonically increasing keyframes, `durationSec` in `(0.05..=120.0]`. Valid `ease`: `linear`, `in_out_cubic`, `in_out_sine`, `out_back`, `anime_snap`, `anime_anticipation`, `anime_overshoot`, `anime_hold`, `snappy_in_out`, `step`.

```json
{
  "version": 1,
  "id": "wave_greeting",
  "durationSec": 2.0,
  "looping": false,
  "keys": [
    { "t": 0.0, "ease": "in_out_cubic", "crouch": 0.05, "armR": { "raise": 0.15, "bend": 0.15 } },
    { "t": 1.0, "ease": "in_out_cubic", "crouch": 0.12, "headRoll": 8.0, "armR": { "raise": 0.88, "out": 0.35, "bend": 0.30 } },
    { "t": 2.0, "ease": "in_out_cubic", "crouch": 0.05, "armR": { "raise": 0.15, "bend": 0.15 } }
  ]
}
```

---

## 4. VRM Variant (`GltfVariantSpec`) — Recolor & UV Decals

Deterministic CPU recolor + UV decal compositing on a copied RGBA texture (`<= 2048x2048`, `<= 16` decals per model). VRoid material conventions: `*_SKIN`, `*_CLOTH`, `*_HAIR`, `*_FACE`, `*_EYE`.

```json
{
  "recolors": [
    { "material": "Tops_01_CLOTH", "hueShiftDeg": 120.0, "satScale": 1.15, "valScale": 0.95, "tintHex": "#2c6cb0", "tintStrength": 0.35 }
  ],
  "decals": [
    {
      "id": "emblem_1",
      "material": "Tops_01_CLOTH",
      "uvRect": [0.3, 0.3, 0.55, 0.55],
      "paint": {
        "version": 1,
        "size": [128, 128],
        "ops": [{ "op": "ellipse", "cx": 64.0, "cy": 64.0, "rx": 40.0, "ry": 40.0, "color": "#ffd84d" }]
      }
    }
  ]
}
```

---

## 5. Optional VRM Model Profile (`*.profile.json` — `ModelProfileSpec`)

Without a profile, VRM actors animate 100% generically from `humanoid_map` and `spring_chains` (zero node-name heuristics). Max `32 KiB`, `<= 32` secondary rules.

```json
{
  "version": 1,
  "id": "custom_companion",
  "hemBand": [0.40, 0.52],
  "clothMaterialKeywords": ["tunic"],
  "secondaryNodes": [
    { "match": "backpack", "exact": true, "kind": "backpack_bounce" }
  ]
}
```
