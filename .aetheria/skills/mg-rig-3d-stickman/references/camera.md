# Aetheria Rig 3D / 2.5D Camera Grammar (`mg-rig-3d-stickman`)

1. **Default Lens & Framing:** `fov: 38` deg, `dist: 3.4..4.0` m, `height: 0.28..0.35` m above actor pelvis so the character occupies 62–72% of frame height with clean headroom above afro/hair.
2. **Continuous Camera Modes:**
   - `track` / `static_track`: follows `target` actor smoothly along world movement without jarring jump cuts.
   - `orbit`: sweeps `angle_deg -> angle_to_deg` smoothly around seated or hero dialogue beats (`-14° -> +18°`).
   - `push` / `pull`: eases distance in/out for emotional beats and reveals.
   - `crane` / `ots`: elevates or shifts over-the-shoulder for two-actor dialogue scenes.
3. **2.5D Parallax Alignment:** Keep `angle_deg` within `-22°..+22°` when `mode: "2.5d-ghibli"` uses layered watercolor backdrop cards so perspective depth feels natural without showing card edges.
4. **Subtle Handheld Life:** Use `shake: 0.15..0.35` only on impact/reaction beats; keep dialogue and seated shots steady (`shake: 0`).
