# Aetheria Rig Engine Contract (`RIG_API.md`)

Pure-Rust GPU rigging, biomechanics, physics, and MToon toon renderer (`aetheria-rig`).

## Mulai Cepat Maksud (`timeline[].intent` + Resep Data — Jalur Utama)

Untuk permintaan gerak biasa, nyatakan **WHAT** via field beat (`yawTo`, `moveTo`, `focusTarget`, `reachProp`, `reachHand`, `handPose`) dan **`timeline[].intent`** (`<= 4` per beat); mesin menghitung durasi, kurva, IK kaki/tangan, dan anti-kliping:

```json
{
  "stage": { "props": [{ "id": "box", "kind": "box", "pos": [0.4, 0.0, 0.4] }] },
  "actors": [{ "id": "hero", "preset": "aria" }],
  "timeline": [
    {
      "t": [0.0, 2.5],
      "actor": "hero",
      "focusTarget": "box",
      "intent": [{ "recipe": "wave", "params": { "side": "right", "intensity": 0.7 } }]
    }
  ]
}
```

- **Workflow:** (1) panggil `rig_studio({ action: "describe", topic: "recipes" })` (`topics`: `recipes | channels | semantics | errors | capabilities`, masing-masing `<= 2 KiB`); (2) tulis `rig-film.json`; (3) verifikasi lewat `rig_studio({ action: "design_preview", specPath: "rig-film.json" })` -> baca `digest`, `unknownKeys`, `normalized`, `suggestions[].patch` (RFC 6902), `qaV2`; (4) jalankan `render` setelah `status == "pass"`.
- **Alur Konsep Universal (`universal_motion`):** (1) `discover_capabilities` -> (2) tulis `intent` (`capabilities[]` + `scenePlan.beats[]`) -> (3) `orchestrate` + `design_preview` (cek gratis sebelum render) -> (4) QC stills -> `render` + `qa` & laporan jujur.
- **Durasi otomatis:** bila `durationSec` pada `intent` dihilangkan, mesin memakai sisa panjang beat diklem ke rentang resep (dengan peringatan bernomor bila beat terlalu pendek).
- **Aturan tumpukan (`overlay`):** `intent` beat berjalan dalam waktu lokal beat setelah `actor` overlay dan sebelum `focusTarget`/`reachProp`. Dua `intent` pada satu beat tidak boleh menyentuh `group` tulang yang sama (`[PERIKSA]`). Identitas tak dikenal selalu gagal eksplisit `[PERIKSA]` dengan kandidat terdekat (tanpa fallback diam-diam).
- **Fisika & Partikel 3D:** Gunakan `physics` (`MeshRef` `prop:<id>` untuk `Fixed` cekung `<= 20k` segitiga, `Compound` `<= 16` konveks), `actors[].clothMeshes` (`pinnedBindings`, `collidersFrom: "anime_humanoid"`, `friction`), dan `emitters[]` (`footstep_dust`, `impact_spark`, `anime_rain`, `sakura_petal`, `stylized_puff`). Semua deklaratif tanpa vertex/keyframe inline.
- **Generator Parametrik Universal:** `stage.props[].generator` (`ParametricGeneratorSpec`: `family` `building|tree|road|vehicle|furniture|machine|primitive|composite`, `dimensions`, `params`, `operators`, `seed`, `children`, `materialSlots`) membangun geometri prosedural deterministik dengan guard siklus & budget.

---

**Legacy & Low-Level Reference:**
4. Export final MP4: `rig_studio({ action: "render", specPath: "rig-film.json", outputName: "<slug>.mp4" })`.

Unknown IDs (preset, hair/module, bone, palette slot, material, ease) always fail loudly with `[PERIKSA]` + valid options (no silent fallback).

---

## 1. `rig-film.json` (`RigFilmSpec`) — Complete Example

Supports `renderProfile` (`"npr_v3"` | `"npr_v2"` | `"legacy"`), `painterlyStrength` (`0.0..=1.0`), `.vrm`/`.glb` (`modelPath`, `modelProfile`, `variant`, `retargetClipPath`), procedural characters (`preset` + `styleOverride.palette`/`modules`, or custom `characterDef`/`inlineCharacterDef`), `controlRigKeys`, `constraints` (`CopyLocation|CopyRotation|LimitLocation|LimitRotation|TrackTo|Floor|FollowPath`), `clothMeshes` (`stage.clothMeshes` / `actors[].clothMeshes`), `physics` / `physicsBake` (Rapier3D rigid bodies & joints driving matching `stage.props`), `timeline[].motionClip` (`*.motion.json`), `stepOffset` & `noiseStrength` F-modifiers, `markerTrackPath`, `partSet`/`inlinePartSet` (`@palette.<slot>` & `spring`), `skinPreset`, `paletteSwap`, `manualPoses`, `springBones`, `camera[].mode: "union_fit"` (`fitSamples`, `margin`), and `audio.vo` WAV lip-sync. Also supports `rig_studio` actions `cutout_slice` (`vectorize`, `maxColors`, `gridSnap`, `outlineWidthPx`, `pinnedColors`, `excludedColors`, `paletteEdits`) and `physics_intent` tool (`intent` -> `PhysicsBake`).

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
- `controlRigKeys`: strict 1-DOF elbow (`6°..132°`) & knee hinges, torso anti-clipping, grounded 2-Bone Foot IK when `leg.lift <= 0.02`. Ranges (from `control_channels.json` via `describe`): `turnYawDeg` `[-180, 180]` (wrap), `crouch` `[0, 1]`, `jumpHeight` `[0, 2]`, `leanForward` `[-0.6, 1]`, `leanSide`/`chestTwist`/`hipSway` `[-1, 1]`, `headYaw` `[-65, 65]`, `headPitch` `[-38, 38]`, `headRoll` `[-30, 30]`. Also supports `actors[].channelMotionPath` (`*.channel.json`) and `actors[].inlineChannelMotion` (priority: `markerTrackPath` > `channelMotion` > `controlRigKeys` > procedural).
- `markerTrackPath`: workspace-relative path to `markers.json` produced by `core/ref_extractor/marker_tracker.py` (13 anatomical markers).
- `partSet` / `inlinePartSet`: up to `24` procedural 3D parts (`box`, `sphere`, `capsule`, `lathe`, `sweep`) anchored to humanoid bones (or VRM joints when `modelPath` is set); supports `"color": "@palette.<slot>"` and `"spring": "hair" | "bowtie" | "secondary"`.
- Timed Props, Camera Easing & Semantic Targets: `stage.props[].keys` (`t, pos, pathPoints, yaw, scale, ease`) + `attachTo` (`{ actor, bone, offset, fromT, toT }`), `camera[].ease`, `channelMotion.layerMode` & `actors[].controlRigLayerMode` (`"replace" | "overlay"` over walk/clip), and `timeline[].{focusTarget, reachProp, reachHand}`. Cross-refs validated with `[PERIKSA]`.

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

Max `64 KiB`, `1..=256` monotonically increasing keyframes, `durationSec` in `(0.05..=120.0]`. Valid `ease`: any `fcurve` preset (`linear`, `in_*`/`out_*`/`in_out_*` across `quad`/`cubic`/`quart`/`quint`/`sine`/`circ`/`back`/`bounce`/`elastic`, `anime_snap`, `anime_anticipation`, `anime_overshoot`, `anime_hold`, `snappy_in_out`, `step`).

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

---

## 6. Gerak Sebagai Angka (`*.channel.json` — Channel Motion)

Stateless (`<= 16 KiB`, `duration` `0.05..=60s`, `<= 40` tracks, `<= 64` keys, `<= 3` osc per track, `<= 64` events). Call `rig_studio({ action: "describe" })` (`controlChannels`) for all 33 continuous + 4 discrete channels, units (`norm`, `deg`, `m`, `scale`), and numeric anchors (e.g. `armR.raise`: `0.5`=shoulder, `1.0`=overhead; `crouch`: `0`=standing, `1.0`=deep squat; omit `squash.*` to keep auto volume squash). Optional **Tier 2** `customChannels` (`<= 16`): bind extra degree channels directly to any `BoneId` (`bone`, `axis`: `"pitch"|"yaw"|"roll"`, `min`, `max` in `[-180..=180]`, `default`, `wrap`).

**Composition Order:** `final(t) = clamp_or_wrap(base(t) + sum_k amp_k * env_k(t) * sin(2*pi*(hz_k*t + phase_k)))`, where `base` is at most one of:
- `keys`: `[[t, v], [t, v, "ease"]]` (per-channel easing)
- `rate`: `{ "from": v0, "keys": [[t, dv_dt]] }` (closed-form integral `from + ∫ r(s) ds`, allows multi-turn `>360°` on `turnYawDeg`)
- `follow`: `{ "of": "<ch>", "lagSec": 0..2, "gain": k }` (unclamped `gain * src(max(0, t - lagSec))`, depth `<= 3`)
- `events`: `[[t, "handPose"|"handLPose"|"handRPose", "open"|"relaxed"|"fist"|"grip"|"point"|"peace"|"clasp"], [t, "lookAtCamera", true|false]]`

```json
{
  "version": 1,
  "id": "wave_and_turn_example",
  "duration": 3.0,
  "loop": false,
  "customChannels": [
    { "id": "wristFlickR", "bone": "HandR", "axis": "roll", "min": -30, "max": 30 }
  ],
  "tracks": [
    { "ch": "turnYawDeg", "rate": { "from": 0, "keys": [[0, 0], [1.0, 45], [2.5, 0]] } },
    { "ch": "armR.raise", "keys": [[0, 0.0], [0.6, 0.9, "in_out_cubic"], [2.4, 0.9], [3.0, 0.0, "in_out_cubic"]] },
    { "ch": "armR.out", "keys": [[0, 0.3]], "osc": [{ "amp": 0.25, "hz": 1.6, "phase": 0.0, "env": [[0.5, 0], [0.8, 1], [2.2, 1], [2.5, 0]] }] },
    { "ch": "armR.twist", "follow": { "of": "armR.out", "lagSec": 0.1, "gain": 0.5 } },
    { "ch": "wristFlickR", "follow": { "of": "armR.out", "lagSec": 0.08, "gain": 30 } }
  ],
  "events": [[0.0, "lookAtCamera", true], [0.5, "handRPose", "open"], [2.6, "handRPose", "relaxed"]]
}
```

**Reading `qaV2` (`aetheria.channel_qa.v1` from `design_preview` / `qa`):**
- `channels[].satPct`: clamping % (`warn >= 10%`, `fail >= 40%` — reduce `amp`, `gain`, or `rate`)
- `joints[].peakAngVelDegS`: peak joint speed (`warn >= 720°/s`, `fail >= 1440°/s`)
- `feet.{plantedDriftMaxM, groundPenMaxM, clampFrames}`: checked on EVERY `ground_locked` frame (`drift warn >= 0.008 m`, `fail >= 0.025 m`; `pen fail > 0.005 m`)
- `seam.jumpRatio` (`warn > 6.5x`), `aliasRisk` (`hz > fps/2`), `issues`: deterministic numeric fixes (no `includeImages` needed until `status == "pass"`).

---

## 7. Unified Anime Base & Character Blueprint (`aetheria.character-blueprint/v1`)

Opt-in smooth continuous DQS anime base via `actors[].skinMode: "unified"` + `morphs` (`headRatio`, `cheekFullness`, `chinSharpness`, `jawWidth`, `faceLength`, `shoulderWidth`, `limbSlimness`, `eyeStyle`, `irisColor`, `mouthShape`), OR compose non-humanoid appendages/creatures with `actors[].blueprintPath` / `inlineBlueprint` (validated by `rig_studio` sub-actions `blueprint_validate`, `blueprint_build`, `compare_silhouette`):
- `skeleton.customChains`: attach procedural chains (`tail`, `ear_L` + `mirrorX: "ear_R"`, `spring`: `"fluffy"|"bouncy"|"cloth"|"stiff"`) to any humanoid bone.
- **Cut-out 2.5D Auto-Pipeline:** Untuk gambar karakter 2D yang di-paste user: jika karakter utuh -> `generate_image(preset: "cutout_front", referenceImagePath, outputPath: "characters/<slug>/sheet_front.png")`; jika sudah lembar cut-out -> langsung `rig_studio(action: "cutout_slice")` -> baca `parts_grid.png` bernomor -> `rig_studio(action: "cutout_bind")` -> cache `characters/<slug>/cutout-rig.json` untuk dipakai ulang gratis.
- `parts[].geometry`: `"tube_lathe"` along custom chain, `"extrude"` 2D polygon, `"revolve"` 2D `[r, y]` lathe; OR `vector2d` (`ellipse|capsule|teardrop|star|freehand`); `modifiers`: `subsurf`, `solidify`, `cloth_folds`, `shrinkwrap`, `curve_ribbon`; `warpOverrides` MLS pins + painterly `paint` (`brush_stroke|wash|hatch|stitch|face_preset`).

```json
{
  "schema": "aetheria.character-blueprint/v1",
  "name": "fox_chibi",
  "skeleton": {
    "mode": "humanoid22",
    "proportions": "chibi",
    "customChains": [
      { "name": "tail", "attach": "Pelvis", "offset": [0, 0.05, -0.1], "dir": [0, 0.3, -1.0], "segments": 4, "length": 0.65, "spring": "fluffy" },
      { "name": "ear_L", "attach": "Head", "offset": [-0.11, 0.16, 0], "dir": [-0.35, 1.0, 0], "segments": 2, "length": 0.22, "spring": "bouncy", "mirrorX": "ear_R" }
    ]
  },
  "base": { "unifiedAnime": true, "morphs": { "headRatio": 1.15, "cheekFullness": 0.35, "chinSharpness": 0.5 } },
  "parts": [
    {
      "id": "fox_tail",
      "geometry": { "type": "tubeLathe", "chain": "tail", "radii": [0.05, 0.12, 0.02], "radialSegments": 10 },
      "skin": { "bones": ["tail"], "autoWeight": "heat" },
      "color": "#F2A65A"
    },
    {
      "id": "fox_ear_L",
      "geometry": { "type": "tubeLathe", "chain": "ear_L", "radii": [0.06, 0.005], "radialSegments": 10 },
      "skin": { "bones": ["ear_L"], "autoWeight": "heat" },
      "mirrorTo": "fox_ear_R",
      "mirrorBones": { "ear_L": "ear_R" },
      "color": "#E67E22"
    }
  ]
}
```


