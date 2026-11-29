import { describe, expect, it } from "vitest";
import {
  applyQuickRigOverrides,
  clampRigTime,
  computeRigDuration,
  formatRigTimecode,
  resolveRigCanvasDimensions,
  type RigFilmSpec,
} from "./rigStudioUtils";

const SAMPLE_SPEC: RigFilmSpec = {
  version: 1,
  mode: "3d-stickman",
  width: 1280,
  height: 720,
  fps: 24,
  stage: { preset: "taman_ghibli_sore", props: [] },
  actors: [{ id: "kribo", preset: "kribo" }],
  timeline: [
    { t: [0, 2.0], actor: "kribo", base: "idle", expr: "senang" },
    { t: [2.0, 6.5], actor: "kribo", base: "walk", expr: "fokus" },
  ],
  camera: [],
};

describe("rigStudioUtils", () => {
  it("computes duration and clamps scrub timestamps cleanly", () => {
    expect(computeRigDuration(SAMPLE_SPEC)).toBe(6.5);
    expect(clampRigTime(-3, 6.5)).toBe(0);
    expect(clampRigTime(99, 6.5)).toBe(6.5);
    expect(clampRigTime(2.3456, 6.5)).toBe(2.35);
    expect(formatRigTimecode(12.5, 24)).toBe("00:12:12");
  });

  it("applies character, stage, expression, and mode overrides immutably and clears style_override on preset switch", () => {
    const withOverride: RigFilmSpec = {
      ...SAMPLE_SPEC,
      actors: [{ id: "kribo", preset: "kribo", style_override: { shirt: "#2c2e34" } }],
    };
    const next = applyQuickRigOverrides(withOverride, {
      characterPreset: "nadia",
      stagePreset: "jalan_senja",
      expression: "semangat",
      mode: "2.5d-ghibli",
    });
    expect(next.actors[0].preset).toBe("nadia");
    expect(next.actors[0].style_override).toBeUndefined();
    expect(next.stage.preset).toBe("jalan_senja");
    expect(next.mode).toBe("2.5d-ghibli");
    expect(next.timeline.every((b) => b.expr === "semangat")).toBe(true);
    // Original spec must remain untouched
    expect(withOverride.actors[0].preset).toBe("kribo");
    expect(withOverride.actors[0].style_override).toEqual({ shirt: "#2c2e34" });

    // Keeping the same preset preserves style_override
    const samePreset = applyQuickRigOverrides(withOverride, {
      characterPreset: "kribo",
      stagePreset: "taman_ghibli_sore",
      expression: "senang",
      mode: "3d-stickman",
    });
    expect(samePreset.actors[0].style_override).toEqual({ shirt: "#2c2e34" });
  });

  it("applies 9:16 TikTok dimensions, Anime On-2s stepped fps, .vrm/.glb modelPath, and 2D SpriteClip", () => {
    expect(resolveRigCanvasDimensions("9:16")).toEqual({
      renderWidth: 1080,
      renderHeight: 1920,
      previewWidth: 360,
      previewHeight: 640,
    });
    const tiktokSpec = applyQuickRigOverrides(
      { ...SAMPLE_SPEC, camera: [{ t: [0, 6.5], mode: "track", dist: 3.8, fov: 38 }] },
      {
        characterPreset: "aria",
        stagePreset: "jalan_senja",
        expression: "semangat",
        mode: "2.5d-ghibli",
        aspect: "9:16",
        animeOnTwos: true,
        modelPath: "models/aria.vrm",
        modelAnimation: "run",
        spriteClipDir: "sprites/aria-walk",
      }
    );
    expect(tiktokSpec.width).toBe(1080);
    expect(tiktokSpec.height).toBe(1920);
    expect(tiktokSpec.anime_stepped_fps).toBe(12);
    expect(tiktokSpec.actors[0].model_path).toBe("models/aria.vrm");
    expect(tiktokSpec.actors[0].model_animation).toBe("run");
    expect(tiktokSpec.actors[0].sprite_clips?.walk).toBe("sprites/aria-walk");
    expect(tiktokSpec.camera[0].fov).toBe(42);
  });
});
