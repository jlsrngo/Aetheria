# Aetheria Rig Engine Contract (`RIG_API.md`)

Aetheria's pure-Rust GPU rigging engine (`aetheria-rig`) handles **natural character biomechanics, physics, skinning, and rendering** so the LLM only authors compact declarative JSON (`rig-film.json`) and focuses skills purely on **visual style & storytelling**.

## Agent Workflow (4 Steps)
1. **Inspect presets & closed clip vocabulary:** call `rig_studio({ action: "presets" })` and `rig_studio({ action: "list_clips" })` (returns only `id`, `tag`, `durasiDetik`).
2. **Write `rig-film.json`** inside the active isolated workspace using `write` — pick real mocap motion styles via `timeline[].clip_id` (validated by `[PERIKSA]`).
3. **Self-verify motion & visuals:**
   - `rig_studio({ action: "qa", specPath: "rig-film.json" })` — checks `ikFootDriftMaxM`, `ikClampFrames`, `groundPenetrationMaxM`, `contralateralWalkOk`, and attaches an 8-frame contact-travel strip to vision.
   - `rig_studio({ action: "preview", specPath: "rig-film.json", timestamps: [0.5, 2.5, 5.0] })` — attaches GPU-rendered frames directly to vision.
4. **Export MP4:** `rig_studio({ action: "render", specPath: "rig-film.json", outputName: "<slug>.mp4" })`.

## Minimal `rig-film.json` Schema (9:16 TikTok-First)
```json
{
  "version": 1,
  "mode": "3d-stickman",
  "width": 1080,
  "height": 1920,
  "fps": 24,
  "anime_stepped_fps": 12,
  "audio": { "vo": "audio/vo.wav" },
  "stage": {
    "preset": "jalan_senja",
    "backdrop_25d": "img/anime_bg.png",
    "props": [
      { "id": "bench_1", "kind": "park_bench", "pos": [1.4, 0.0, -0.25], "seat_height": 0.28 }
    ]
  },
  "actors": [
    {
      "id": "hero",
      "preset": "aria",
      "model_path": "models/aria.vrm",
      "start_pos": [0, 0, 0],
      "start_yaw": 15,
      "scale": 1.0
    }
  ],
  "timeline": [
    { "t": [0.0, 1.5], "actor": "hero", "base": "idle", "upper": "wave", "expr": "senang" },
    { "t": [1.5, 4.0], "actor": "hero", "base": "walk", "move_to": [1.4, 0, 0], "yaw": 85, "yaw_to": 85, "ease": "anime_snap", "expr": "semangat" }
  ],
  "camera": [
    { "t": [0.0, 4.0], "mode": "track", "target": "hero", "dist": 3.2, "height": 0.42, "fov": 44 }
  ]
}
```

## Actor Rendering Modes (Pick Best Asset Available)
1. **Real Anime 3D Model (`.vrm` / `.glb`) — Highest 3D Quality:**
   - Set `actors[].model_path` (workspace-relative, e.g. `"models/aria.vrm"`).
   - Engine automatically applies **MToon textured cel-shading + ink outline**, **4-bone skeletal skinning**, **VRM 0.x/1.0 SpringBone hair/cape/skirt physics**, **BlendShape expressions & WAV lip-sync**, and **humanoid retargeting** (or embedded glTF clip via `model_animation`).
2. **2D Animated `SpriteClip` (ala hand-drawn / AI anime sprite sets):**
   - Convert a video/GIF once via `rig_studio({ action: "sprite_ingest", inputVideoPath: "raw/walk.mp4", outputDir: "sprites/walk", mode: "loop", fps: 12 })`.
   - Bind via `actors[].sprite_clips: { "idle": "sprites/idle", "walk": "sprites/walk", "run": "sprites/run" }`.
3. **Built-in Procedural Presets (`aria`, `mannequin`, `kribo`, `habibie`, `bos`, `nadia`, `sari`, `raka`):**
   - Instant zero-asset fallback; supports `hide_mannequin_body`, custom `pointers`, and 2.5D LBS `attachments` (`skin_bones`).

## Natural Motion & Timing Features (Handled by Engine)
- **Base Actions & Closed Mocap Vocabulary:** use `clip_id: "<id from list_clips>"` (e.g. `s2_walk_neutral`, `s2_walk_proud`, `s2_walk_depressed`, `s2_idle_neutral`, `s3_walk_straight`, `s3_idle_standing`, `s3_walk_brisk`) for licensed mocap motion with automatic +Z heading alignment, grounding, and 0.28s crossfades; or procedural `base`: `idle`, `walk`, `run`, `sneak`, `attack`, `jump`, `hurt`, `sit_front`, `stand_up`, `turn`, `turn_360`, `stand_then_turn_360`.
- **Curved Paths:** `path_points: [[x,y,z], ...]` + `orient_to_path: true`.
- **Upper Overrides:** `wave`, `point`, `shrug`, `think_chin`, `hold_prop`, `talk_gesture` (can layer on top of `clip_id` mocap beats!).
- **Articulated 5-Finger Hand Poses:** set `hand_pose` (or per-hand `hand_l_pose` / `hand_r_pose`) to `relaxed`, `open` (`wave`), `fist`, `grip`, `point`, `peace`, or `clasp` (auto-selected for `wave`, `point`, `hold_prop`, and close hand-clasping).
- **Blender/Anime F-Curves (`ease` or `manual_poses[].bezier`):** `anime_snap`, `anime_anticipation`, `anime_overshoot`, `anime_hold`, `snappy_in_out`, `step`, or explicit `[x1, y1, x2, y2]`.
- **Anime *On-2s* Timing:** set `anime_stepped_fps: 12` (snappy 12fps anime character holds while camera stays silky at 24/30fps).
- **Audio Lip-Sync:** point `audio.vo` to a workspace `.wav` file for automatic formant visemes (`A/I/U/E/O/M/F`) + talk micro-gestures.
