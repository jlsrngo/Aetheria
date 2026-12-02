---
name: stock-motion-prompts
description: Create original, technically consistent prompts and production briefs for stock-oriented motion graphics. Avoid trademarks, copied styles, and unsupported licensing claims.
---

# Stock Motion Prompt Skill

Use this skill when user requests stock-oriented motion graphics or prompt/brief preparation. It gives general production guidance, not legal advice or a guarantee that a work meets any marketplace's current rules. Follow user's chosen platform requirements when supplied; verify current requirements before delivery.

## Prompt workflow

1. Extract requested subject, visual theme, palette, mood, motion, duration, aspect ratio, resolution, frame rate, and intended use. Ask about missing constraints that affect output; otherwise choose reasonable defaults and state them.
2. Describe an original visual concept using concrete objects, composition, lighting, materials, depth, and motion. Do not name an artist, studio, franchise, living creator, trademark, or existing work as a style target. Translate references into general visual attributes instead.
3. Specify what must not appear: accidental lettering, logos, watermarks, interface elements, recognizable protected characters, or unrelated objects. Allow intentional text only when user explicitly asks for it and has rights to use it.
4. Make timing deterministic when output must be rendered or inspected at arbitrary timestamps: define every animated value as a function of time, avoid wall-clock state and unseeded randomness, and use periodic motion only when seamless looping is required.
5. Keep the brief internally consistent. Match canvas dimensions and frame rate to requested delivery settings; do not assume a platform preset. Specify whether audio is wanted rather than silently adding or removing it.
6. Request a clean start, continuous readable action when appropriate, and a considered ending. Avoid mandatory transitions, motion, or effects that conflict with the subject.
7. Prefer original procedural visuals or assets the user has permission to use. Record asset sources and license details when external assets are involved; do not claim clearance without evidence.

## Reusable prompt structure

```text
Create an original [duration] motion graphic for [intended use].
Subject and visual idea: [specific description].
Composition: [framing, layout, focal point, negative space].
Palette and lighting: [colors, contrast, light direction, atmosphere].
Motion: [what moves, direction, pace, timing, and whether loop continuity is required].
Delivery: [width x height], [frame rate], [audio: yes/no], [format if known].
Include: [required elements].
Exclude: unintended text, logos, watermarks, interface chrome, unrelated objects, and unlicensed third-party assets.
Keep imagery original; use general visual descriptors, not named-artist or protected-IP imitation.
```

## Metadata notes

If metadata is requested, derive title and keywords from the actual finished visuals, not only the prompt. Use concise descriptive language, remove duplicates, and exclude brands, artist names, and claims unsupported by the project. Apply destination-specific field limits only after checking current platform documentation.
