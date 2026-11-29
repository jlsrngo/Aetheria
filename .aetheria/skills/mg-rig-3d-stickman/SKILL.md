---
name: mg-rig-3d-stickman
description: "Pure-Rust 3D-Stickman & 2.5D Ghibli Chibi rigging engine skill driven by declarative rig-film.json, 22-bone 2-Bone IK + Ground Lock, 39 curved 2D expressions, BVH mocap retargeting, WAV formant lip-sync, and headless wgpu GPU rendering."
tags:
  - motion-graphics
  - 3d-rig
  - 3d-stickman
  - ghibli-chibi
  - wgpu-toon
  - bvh-mocap
command: /mg-rig-3d-stickman
---

# Aetheria Rig 3D-Stickman & 2.5D Ghibli (`mg-rig-3d-stickman`)

Use this skill when the user wants **3D-Stickman** or **2.5D Ghibli Chibi** character animation rendered natively on GPU via `aetheria-rig` (zero external Blender, zero Chromium overhead).

## Supported Modes & Formats
- **Modes:** `"3d-stickman"` (3D toon diorama + inverted-hull ink outlines + curved 2D expressive face) and `"2.5d-ghibli"` (3D toon characters integrated with layered watercolor parallax backdrop PNG cards).
- **Resolutions:** `1280×720` (16:9), `1920×1080` (16:9), or `720×1280` / `1080×1920` (9:16 TikTok portrait) at `24 fps` or `30 fps`.

## Built-in Catalog
- **Character Presets:** `aria` (6.5-head Anime Hero with 9.81 m/s² gravity & Verlet flowing red scarf/teal cape + sword), `mannequin` (neutral motion-reference dummy), `kribo`, `habibie`, `bos`, `nadia`, `sari`, `raka` (all support `proportions: "chibi" | "anime"`, `style_override` hex colors, `glasses`, and `hair_style`).
- **Stage Presets:** `taman_ghibli_sore`, `kafe_hangat`, `jalan_senja`, `studio_putih`.
- **3D Props:** `park_bench` (`seat_height`), `table`, `tree`, `street_lamp`, `box`.
- **Base Actions (Layer 0 — Ground-Locked 2-Bone IK + Ballistic Gravity):** `idle`, `walk`, `run`, `sneak`, `attack`, `jump` / `jump_land`, `hurt`, `sit_front`, `stand_up`, `turn`, `turn_360`, `stand_then_turn_360` (or `bvh: "mocap/clip.bvh"` for Mixamo/CMU mocap retargeting). Supports curved arc-length `path_points: [[x,y,z], ...]` + `orient_to_path: true` so walks curve naturally around props with zero foot-slip, plus 9 Penner easing families (`in/out/in_out` for `quad`, `cubic`, `quart`, `quint`, `sine`, `back`, `circ`, `bounce`, `elastic`) and automatic `Head`/`ForeArm` angular pendulum follow-through (`actors[].spring_bones`).
- **2.5D Video-to-Sprite Pipeline (`POST /api/studio/rig/sprite-ingest`):** Converts any short action video/GIF into a transparent soft-matte keyed, ground-registered, auto-looped `sprite-clip.json` package + `review-sheet.png`. Bind extracted clips to an actor via `actors[].sprite_clips: { "idle": "sprites/aria-idle", "walk": "sprites/aria-walk", "run": "sprites/aria-run" }` to play hand-drawn/AI anime characters inside any 2.5D/3D stage with camera tracking and shadows.
- **Upper Overrides (Layer 1 — Masked Upper Body):** `wave`, `point`, `shrug`, `think_chin`, `hold_prop`, `talk_gesture`.
- **Face Layer (Layer 2 — 39 Expressions + Auto WAV Lip-Sync):** `netral`, `senang`, `tenang`, `kaget`, `mikir`, `marah`, `sedih`, `semangat`, `jahil`, `malu`, `bingung`, `ngantuk`, `bangga`, `takut`, `fokus`, `sarkas`, `lega`, `curiga`, `terharu`, `kagum`, `lelah`, `serius`, `optimis`, `kecewa`, `lucu`, `panik`, `sombong`, `ramah`, `penasaran`, `yakin`, `ragu`, `kocak`, `santuy`, `kritis`, `antusias`, `syok`, `nyengir`, `melongo`, `tegang`.

## Mannequin Motion-Reference + Custom Pointer & LLM Artwork Attachment Contract
Users can open the **Mannequin** popup in Studio to pose the 22-bone mannequin interactively, drag IK motion dots, add custom anchor pointers, and save to `rig-film.json` (`GET/POST /api/studio/rig/spec`). The LLM reads and extends the exact same JSON:
- `actors[].pointers`: custom named anchor points bound to any bone (`{ "id": "topi", "bone": "Head", "offset": [0, 0.25, 0] }`). The LLM can add or move pointers whenever asked.
- `actors[].attachments`: attach LLM-generated PNG character parts or props (`{ "id": "hero_head", "target": "Head", "image": "img/hero_head.png", "size": [0.55, 0.55], "offset": [0, 0, 0.04], "billboard": true }`). Target any bone (`Head`, `SpineUpper`, `UpperArmL/R`, `ForeArmL/R`, `HandL/R`, `Pelvis`, `ThighL/R`, `ShinL/R`, `FootL/R`) or custom pointer id. Add `"skin_bones": ["UpperArmR", "ForeArmR"]` (or `["Pelvis", "SpineLower", "SpineUpper"]` / `["ThighL", "ShinL"]`) to bend the PNG smoothly across joints via 2.5D Linear Blend Skinning instead of a rigid card.
- `actors[].hide_mannequin_body`: set `true` when replacing the mannequin's neutral limbs with custom LLM-drawn PNG character parts so only the custom artwork renders while 100% driven by the mannequin's natural 22-bone IK motion.
- `actors[].manual_poses`: timestamped manual IK pose keyframes (`t`, `pelvis`, `head_euler_deg`, `hand_l`, `hand_r`, `foot_l`, `foot_r`, `spine_euler_deg`) smoothly interpolated onto the rig.
- `POST /api/studio/rig/joints`: returns exact 3D world/local coordinates and projected 2D screen `(u, v)` coordinates for all joints and custom pointers at any timestamp `t`.

## Authoring & Verification Workflow (LLM-Driven via `rig_studio` Tool)
Full JSON schema & anime capabilities live in `.aetheria/reference/RIG_API.md` (supports `.vrm`/`.glb` MToon + VRM SpringBone, 2D `SpriteClip`, `.bvh` grounded mocap, Blender Bezier F-Curves `anime_snap`/`anime_overshoot`/`anime_hold`, and `anime_stepped_fps: 12` on-2s timing).
1. Inspect available presets via `rig_studio({ action: "presets" })`.
2. Write declarative `rig-film.json` inside the active isolated workspace using `write` (prefer `1080×1920` 9:16 portrait for TikTok/Reels; bind `actors[].model_path` for `.vrm`/`.glb` or `actors[].sprite_clips` for 2D anime clips whenever available).
   - Connect `sit_front` beats to a matching `target_prop` (`park_bench` with `seat_height: 0.28`) so Ground Lock keeps both shoes flat at `y = 0`.
   - Point `audio.vo` to a workspace `.wav` file for automatic formant lip-sync (`A/I/U/E/O/M/F`) and talk micro-gestures.
3. Run `rig_studio({ action: "qa", specPath: "rig-film.json" })` to inspect quantitative motion metrics (`ikFootDriftMaxM`, `ikClampFrames`, `groundPenetrationMaxM`, `contralateralWalkOk`) and the attached contact-travel review strip in vision. Fix any `"fail"` before exporting.
4. Run `rig_studio({ action: "preview", specPath: "rig-film.json", timestamps: [0.5, 2.5, 5.0] })` to visually verify rendered frames in vision.
5. Export the final H.264 MP4 via `rig_studio({ action: "render", specPath: "rig-film.json", outputName: "<slug>.mp4" })`.
