import { describe, expect, it } from "vitest";
import type { AudioArrangementSchema, FilmTimelineSchema } from "../types/filmProject";
import {
  createTimelineHistory,
  moveOrTrimAudioClip,
  pushTimelineSnapshot,
  redoTimelineSnapshot,
  reorderTimelineShot,
  restoreTimelineCheckpoint,
  saveTimelineCheckpoint,
  splitTimelineShot,
  trimTimelineShot,
  undoTimelineSnapshot,
} from "./filmTimelineOps";

function sampleState(): { timeline: FilmTimelineSchema; audio: AudioArrangementSchema } {
  return {
    timeline: {
      schemaVersion: 1,
      projectId: "demo",
      fps: 24,
      videoClips: [
        { id: "vc1", sceneId: "s1", shotId: "sh1", startFrame: 0, inFrame: 0, outFrame: 48, locked: false },
        { id: "vc2", sceneId: "s1", shotId: "sh2", startFrame: 48, inFrame: 0, outFrame: 72, locked: false },
      ],
      audioTracks: [
        { track: "dialogue", muted: false, solo: false },
        { track: "music", muted: false, solo: false },
        { track: "ambient", muted: false, solo: false },
        { track: "sfx", muted: false, solo: false },
      ],
      revision: 1,
      updatedAt: "2026-12-03T12:00:00Z",
    },
    audio: {
      schemaVersion: 1,
      projectId: "demo",
      clips: [
        {
          id: "dl1",
          track: "dialogue",
          sceneId: "s1",
          shotId: "sh1",
          assetPath: "audio/dl1.wav",
          startSec: 0,
          endSec: 1.8,
          inOffsetSec: 0,
          gainDb: 0,
          fadeInSec: 0.02,
          fadeOutSec: 0.02,
          allowDialogueOverlap: false,
          volumeKeyframes: [],
        },
        {
          id: "bgm1",
          track: "music",
          assetPath: "audio/bgm.wav",
          startSec: 0,
          endSec: 5,
          inOffsetSec: 0,
          gainDb: -8,
          fadeInSec: 0.2,
          fadeOutSec: 0.4,
          allowDialogueOverlap: false,
          volumeKeyframes: [],
        },
      ],
      duckingRules: [],
      revision: 1,
      updatedAt: "2026-12-03T12:00:00Z",
    },
  };
}

describe("filmTimelineOps (Fase 5 non-destructive editing)", () => {
  it("reorders, splits, trims with dialogue warning, and guards audio overlap", () => {
    const base = sampleState();
    const reordered = reorderTimelineShot(base.timeline, "vc2", 0);
    expect(reordered.videoClips.map((c) => c.id)).toEqual(["vc2", "vc1"]);
    expect(reordered.videoClips[1].startFrame).toBe(72);

    const split = splitTimelineShot(base.timeline, "vc1", 24);
    expect(split.videoClips).toHaveLength(3);
    expect(split.videoClips[1].startFrame).toBe(24);

    const trimmed = trimTimelineShot(base.timeline, base.audio, "vc1", 0, 24);
    expect(trimmed.warnings).toHaveLength(1);
    expect(trimmed.warnings[0].code).toBe("DIALOGUE_OVERRUN");
    expect(trimmed.timeline.videoClips[1].startFrame).toBe(24);

    const movedBgm = moveOrTrimAudioClip(base.audio, "bgm1", 0.5, 4.5);
    expect(movedBgm.clips[1].startSec).toBe(0.5);
  });

  it("supports undo/redo and checkpoint rollback cleanly", () => {
    const base = sampleState();
    let hist = createTimelineHistory(base);
    hist = saveTimelineCheckpoint(hist, "cp_init", "Initial", "2026-12-03T12:00:00Z");

    const editedTimeline = reorderTimelineShot(hist.present.timeline, "vc2", 0);
    hist = pushTimelineSnapshot(hist, { timeline: editedTimeline, audio: hist.present.audio });
    expect(hist.present.timeline.videoClips[0].id).toBe("vc2");

    hist = undoTimelineSnapshot(hist);
    expect(hist.present.timeline.videoClips[0].id).toBe("vc1");

    hist = redoTimelineSnapshot(hist);
    expect(hist.present.timeline.videoClips[0].id).toBe("vc2");

    hist = restoreTimelineCheckpoint(hist, "cp_init");
    expect(hist.present.timeline.videoClips[0].id).toBe("vc1");
  });
});
